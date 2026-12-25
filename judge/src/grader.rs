//! RLVR grader CLI (`carat grade`) and persistent daemon (`carat daemon`).
//!
//! Implements `M4-SEAM-CONTRACT.md` rev 2 §2–§3 using pure Rust `std` plus
//! existing crate dependencies (`regex`, `serde`, `serde_json`, `sha2`) — zero
//! `Cargo.lock` churn.

use crate::check::{check_program_with_ctx, Diag};
use crate::config::{CaratConfig, ParsedOpts, RequestCtx};
use crate::facts::FactsDoc;
use crate::program::facts_to_module;
use crate::spec_diff;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const REQUEST_SCHEMA: &str = "carat.grade.request/1";
const RESPONSE_SCHEMA: &str = "carat.grade.response/1";
const MAX_REQUEST_BYTES: usize = 262_144; // 256 KiB
const MAX_WASM_OUTPUT_BYTES: usize = 1_048_576; // 1 MiB
const MAX_SUN_LEN: usize = 103;
const DEFAULT_TIMEOUT_MS: u64 = 15_000;
const DEFAULT_COMPILE_TIMEOUT_MS: u64 = 60_000;
const DEFAULT_WASM_FUEL: u64 = 50_000_000;
const WASM_MAX_MEMORY_BYTES: u64 = 67_108_864; // 64 MiB
const WASM_MAX_STACK_BYTES: u64 = 1_048_576; // 1 MiB

static WORK_SEQ: AtomicU64 = AtomicU64::new(0);
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}

const SIGINT_NUM: i32 = 2;
const SIGTERM_NUM: i32 = 15;

extern "C" fn handle_shutdown_signal(_sig: i32) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

fn install_shutdown_handlers() {
    SHUTDOWN.store(false, Ordering::SeqCst);
    unsafe {
        signal(SIGINT_NUM, handle_shutdown_signal);
        signal(SIGTERM_NUM, handle_shutdown_signal);
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, String> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let seq = WORK_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{prefix}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&dir);
        let mut db = DirBuilder::new();
        db.recursive(true).mode(0o700);
        db.create(&dir).map_err(|e| format!("create temp dir: {e}"))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeRequest {
    pub schema: String,
    pub id: String,
    pub module: String,
    pub datum_header: String,
    pub candidate_c: String,
    pub mode: String,
    #[serde(default)]
    pub reference_c: Option<String>,
    #[serde(default)]
    pub wasm_test_c: Option<String>,
    #[serde(default)]
    pub expected_datum_hash: Option<String>,
    #[serde(default)]
    pub small_cap: Option<u32>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub compile_timeout_ms: Option<u64>,
    #[serde(default)]
    pub wasm_fuel: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WasmResult {
    pub ran: bool,
    pub exit_code: Option<i32>,
    pub stdout_sha256: Option<String>,
    pub timed_out: bool,
    pub fuel_exhausted: bool,
}

impl WasmResult {
    fn not_run() -> Self {
        Self {
            ran: false,
            exit_code: None,
            stdout_sha256: None,
            timed_out: false,
            fuel_exhausted: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GradeResponse {
    pub schema: &'static str,
    pub id: Option<String>,
    pub verdict: &'static str,
    pub passed: bool,
    pub reward: f64,
    pub candidate_sha256: Option<String>,
    pub datum_hash: Option<String>,
    pub wasm: WasmResult,
    pub diagnostics: Vec<Diag>,
    pub elapsed_ms: u64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn compute_reward(verdict: &str) -> (bool, f64) {
    if verdict == "pass" {
        (true, 1.0)
    } else {
        (false, 0.0)
    }
}

fn finalize_response(
    id: Option<String>,
    is_error: bool,
    candidate_sha256: Option<String>,
    datum_hash: Option<String>,
    wasm: WasmResult,
    diagnostics: Vec<Diag>,
    t0: Instant,
) -> GradeResponse {
    let has_errors = diagnostics.iter().any(|d| d.severity == "error");
    let verdict = if is_error {
        "error"
    } else if !has_errors {
        "pass"
    } else {
        "fail"
    };
    let (passed, reward) = compute_reward(verdict);
    GradeResponse {
        schema: RESPONSE_SCHEMA,
        id,
        verdict,
        passed,
        reward,
        candidate_sha256,
        datum_hash,
        wasm,
        diagnostics,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    }
}

fn error_response(
    id: Option<String>,
    module: &str,
    code: &str,
    message: String,
    candidate_sha256: Option<String>,
    t0: Instant,
) -> GradeResponse {
    let diag = Diag::err(code, module, None, message, None);
    finalize_response(
        id,
        true,
        candidate_sha256,
        None,
        WasmResult::not_run(),
        vec![diag],
        t0,
    )
}

fn is_valid_module_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn is_safe_relative_path(p: &str) -> bool {
    if p.is_empty() || p.starts_with('/') {
        return false;
    }
    let path = Path::new(p);
    if path.is_absolute() {
        return false;
    }
    let mut saw_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => saw_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    saw_normal
}

fn validate_request(req: &GradeRequest) -> Result<(u64, u64, u64), String> {
    if req.schema != REQUEST_SCHEMA {
        return Err(format!(
            "invalid schema '{}': expected '{REQUEST_SCHEMA}'",
            req.schema
        ));
    }
    if req.id.is_empty() {
        return Err("id must be non-empty".to_string());
    }
    if !is_valid_module_ident(&req.module) {
        return Err(format!("invalid module identifier '{}'", req.module));
    }
    if !req.datum_header.ends_with(".h") || !is_safe_relative_path(&req.datum_header) {
        return Err(format!(
            "invalid datum_header '{}': must be a safe relative .h path",
            req.datum_header
        ));
    }
    match req.mode.as_str() {
        "check" | "wasm" | "spec_diff" | "full" => {}
        other => return Err(format!("invalid mode '{other}'")),
    }
    if let Some(ref rc) = req.reference_c {
        if !rc.ends_with(".c") || !is_safe_relative_path(rc) {
            return Err(format!(
                "invalid reference_c '{rc}': must be a safe relative .c path"
            ));
        }
    }
    if matches!(req.mode.as_str(), "spec_diff" | "full") && req.reference_c.is_none() {
        return Err(format!(
            "mode '{}' requires reference_c",
            req.mode
        ));
    }
    if matches!(req.mode.as_str(), "wasm" | "full") && req.wasm_test_c.is_none() {
        return Err(format!(
            "mode '{}' requires wasm_test_c",
            req.mode
        ));
    }
    if let Some(ref h) = req.expected_datum_hash {
        if !is_lower_hex(h, 16) {
            return Err("expected_datum_hash must be 16 lowercase hex chars".to_string());
        }
    }
    if let Some(sc) = req.small_cap {
        if !(1..=4096).contains(&sc) {
            return Err(format!("small_cap {sc} out of bounds [1, 4096]"));
        }
    }
    let timeout_ms = req.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    if !(100..=60_000).contains(&timeout_ms) {
        return Err(format!("timeout_ms {timeout_ms} out of bounds [100, 60000]"));
    }
    let compile_timeout_ms = req
        .compile_timeout_ms
        .unwrap_or(DEFAULT_COMPILE_TIMEOUT_MS);
    if !(1_000..=120_000).contains(&compile_timeout_ms) {
        return Err(format!(
            "compile_timeout_ms {compile_timeout_ms} out of bounds [1000, 120000]"
        ));
    }
    let wasm_fuel = req.wasm_fuel.unwrap_or(DEFAULT_WASM_FUEL);
    if !(1..=500_000_000).contains(&wasm_fuel) {
        return Err(format!(
            "wasm_fuel {wasm_fuel} out of bounds [1, 500000000]"
        ));
    }
    Ok((timeout_ms, compile_timeout_ms, wasm_fuel))
}

/// Strip C line splices (`\\\n`, `\\\r\n`) and comments (`//...`, `/*...*/`)
/// while preserving string and character literals.
fn strip_splices_and_comments(src: &str) -> String {
    // Pass 1: remove line splices.
    let mut unspliced = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            if i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 2;
                continue;
            }
            if i + 2 < chars.len() && chars[i + 1] == '\r' && chars[i + 2] == '\n' {
                i += 3;
                continue;
            }
        }
        unspliced.push(chars[i]);
        i += 1;
    }

    // Pass 2: strip comments, preserving string/char literals.
    let mut out = String::with_capacity(unspliced.len());
    let b = unspliced.as_bytes();
    let mut j = 0;
    while j < b.len() {
        match b[j] {
            b'"' | b'\'' => {
                let q = b[j];
                out.push(q as char);
                j += 1;
                while j < b.len() {
                    let c = b[j];
                    out.push(c as char);
                    j += 1;
                    if c == b'\\' && j < b.len() {
                        out.push(b[j] as char);
                        j += 1;
                    } else if c == q {
                        break;
                    }
                }
            }
            b'/' if j + 1 < b.len() && b[j + 1] == b'/' => {
                j += 2;
                while j < b.len() && b[j] != b'\n' {
                    j += 1;
                }
            }
            b'/' if j + 1 < b.len() && b[j + 1] == b'*' => {
                j += 2;
                while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                    if b[j] == b'\n' {
                        out.push('\n');
                    }
                    j += 1;
                }
                if j + 1 < b.len() {
                    j += 2;
                }
                out.push(' ');
            }
            _ => {
                out.push(b[j] as char);
                j += 1;
            }
        }
    }
    out
}

fn contains_c23_embed(src: &str) -> bool {
    let cleaned = strip_splices_and_comments(src);
    let re = Regex::new(r"(?m)^\s*#\s*embed\b").unwrap();
    re.is_match(&cleaned)
}

fn extract_local_quoted_includes(src: &str) -> Vec<String> {
    let cleaned = strip_splices_and_comments(src);
    let re = Regex::new(r#"(?m)^\s*#\s*include\s*"([^"]+)""#).unwrap();
    re.captures_iter(&cleaned)
        .map(|c| c[1].to_string())
        .collect()
}

/// Resolve `rel` strictly inside `canon_root`, rejecting escaping symlinks, and
/// return `(canonical_path, opened_file)` so reads happen from the checked handle.
fn open_confined_file(canon_root: &Path, rel: &Path) -> Result<(PathBuf, File), String> {
    if rel.is_absolute() {
        return Err(format!("absolute path rejected: {}", rel.display()));
    }
    for comp in rel.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(format!("path escape rejected: {}", rel.display()));
        }
    }
    let joined = canon_root.join(rel);
    let canon = fs::canonicalize(&joined)
        .map_err(|e| format!("cannot resolve '{}': {e}", rel.display()))?;
    if !canon.starts_with(canon_root) {
        return Err(format!(
            "path escapes datum root: {}",
            rel.display()
        ));
    }
    let meta = fs::metadata(&canon)
        .map_err(|e| format!("stat '{}': {e}", rel.display()))?;
    if !meta.is_file() {
        return Err(format!("not a regular file: {}", rel.display()));
    }
    let file = File::open(&canon)
        .map_err(|e| format!("open '{}': {e}", rel.display()))?;
    Ok((canon, file))
}

fn stage_readonly_file(dst: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    if dst.exists() {
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(0o644));
        let _ = fs::remove_file(dst);
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(|e| format!("create {}: {e}", dst.display()))?;
    f.write_all(bytes)
        .map_err(|e| format!("write {}: {e}", dst.display()))?;
    drop(f);
    fs::set_permissions(dst, fs::Permissions::from_mode(0o444))
        .map_err(|e| format!("chmod 0444 {}: {e}", dst.display()))?;
    Ok(())
}

/// Transitively stage `datum_header` and any local `#include "..."` headers
/// from `canon_root` into `hdr_dir` with mode `0444` (F7).
fn stage_headers_transitive(
    canon_root: &Path,
    canon_include_dir: &Path,
    hdr_rel: &str,
    hdr_dir: &Path,
) -> Result<PathBuf, String> {
    let mut queue = vec![PathBuf::from(hdr_rel)];
    let mut visited = std::collections::HashSet::<PathBuf>::new();
    let entry_dst = hdr_dir.join(hdr_rel);

    while let Some(rel) = queue.pop() {
        let (canon_src, mut f) = open_confined_file(canon_root, &rel)?;
        if !visited.insert(canon_src.clone()) {
            continue;
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)
            .map_err(|e| format!("read '{}': {e}", rel.display()))?;
        let dst = hdr_dir.join(&rel);
        stage_readonly_file(&dst, &bytes)?;

        let src_text = String::from_utf8_lossy(&bytes);
        let rel_parent = rel.parent().unwrap_or_else(|| Path::new(""));
        for inc in extract_local_quoted_includes(&src_text) {
            if inc.starts_with('/') || inc.contains("..") {
                return Err(format!(
                    "forbidden include '{inc}' in '{}'",
                    rel.display()
                ));
            }
            let inc_path = Path::new(&inc);
            // If provided by the Carat runtime include dir, do not copy from datum root.
            if canon_include_dir.join(inc_path).is_file() {
                continue;
            }
            // Prefer sibling relative to the including header, then datum root.
            let candidate_rel = rel_parent.join(inc_path);
            if canon_root.join(&candidate_rel).exists() {
                queue.push(candidate_rel);
            } else if canon_root.join(inc_path).exists() {
                queue.push(inc_path.to_path_buf());
            } else {
                return Err(format!(
                    "missing transitive header '{inc}' referenced from '{}'",
                    rel.display()
                ));
            }
        }
    }
    Ok(entry_dst)
}

fn validate_resolved_includes(
    facts: &FactsDoc,
    canon_work_dir: &Path,
    canon_include_dir: &Path,
    canon_hdr_dir: &Path,
) -> Result<(), String> {
    for inc in &facts.preprocessor.includes {
        if inc.target.contains("..") {
            return Err(format!(
                "forbidden parent traversal in #include '{}'",
                inc.target
            ));
        }
        let tpath = Path::new(&inc.target);
        if tpath.is_absolute() {
            let ct = fs::canonicalize(tpath)
                .map_err(|e| format!("cannot canonicalize #include '{}': {e}", inc.target))?;
            if !ct.starts_with(canon_include_dir) && !ct.starts_with(canon_hdr_dir) {
                return Err(format!(
                    "forbidden absolute #include '{}' outside allowed include dirs",
                    inc.target
                ));
            }
        } else if !inc.is_angled {
            let inc_file_parent = Path::new(&inc.file).parent();
            let mut allowed = false;
            let mut candidates = vec![
                canon_hdr_dir.join(tpath),
                canon_include_dir.join(tpath),
            ];
            if let Some(p) = inc_file_parent {
                if p.starts_with(canon_hdr_dir) || p.starts_with(canon_include_dir) {
                    candidates.push(p.join(tpath));
                }
            }
            // Also check datum header subdirectories inside hdr_dir.
            if let Ok(rd) = fs::read_dir(canon_hdr_dir) {
                for entry in rd.flatten() {
                    if entry.path().is_dir() {
                        candidates.push(entry.path().join(tpath));
                    }
                }
            }
            for cand in candidates {
                if cand.exists() {
                    let cc = fs::canonicalize(&cand)
                        .map_err(|e| format!("canonicalize include '{}': {e}", inc.target))?;
                    if cc.starts_with(canon_include_dir) || cc.starts_with(canon_hdr_dir) {
                        allowed = true;
                        break;
                    } else {
                        return Err(format!(
                            "#include '{}' escaped allowed include dirs",
                            inc.target
                        ));
                    }
                }
            }
            if !allowed {
                return Err(format!(
                    "#include '{}' did not resolve inside allowed include dirs",
                    inc.target
                ));
            }
        }

        // Verify the including file itself resides in an allowed dir.
        let fpath = Path::new(&inc.file);
        if fpath.is_absolute() {
            if let Ok(cf) = fs::canonicalize(fpath) {
                if !cf.starts_with(canon_work_dir)
                    && !cf.starts_with(canon_include_dir)
                    && !cf.starts_with(canon_hdr_dir)
                {
                    // System header including another system header is allowed only
                    // for angled includes; reject local includes from unexpected dirs.
                    if !inc.is_angled {
                        return Err(format!(
                            "unexpected include origin '{}' for '{}'",
                            inc.file, inc.target
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn strip_ephemeral_prefixes(mut text: String, prefixes: &[String]) -> String {
    for p in prefixes {
        if !p.is_empty() {
            text = text.replace(p, "");
        }
    }
    text
}

fn normalize_facts_for_check(
    facts: &FactsDoc,
    work_dir_prefixes: &[String],
    hdr_dir_prefixes: &[String],
    include_dir_prefixes: &[String],
) -> FactsDoc {
    let norm = |s: &str| -> String {
        let mut out = s.to_string();
        for p in hdr_dir_prefixes {
            if !p.is_empty() && out.starts_with(p) {
                out = out[p.len()..].to_string();
                break;
            }
        }
        for p in work_dir_prefixes {
            if !p.is_empty() && out.starts_with(p) {
                out = out[p.len()..].to_string();
                break;
            }
        }
        for p in include_dir_prefixes {
            if !p.is_empty() && out.starts_with(p) {
                out = format!("include/{}", &out[p.len()..]);
                break;
            }
        }
        out
    };
    let mut f = facts.clone();
    f.file = norm(&f.file);
    f.header = f.header.as_deref().map(norm);
    // Inline RLVR grading checks all static Carat rules without requiring a
    // pre-existing CBMC ledger file for the candidate habit.
    f.claims.evidence_floor = None;
    for b in &mut f.bodies {
        b.file = norm(&b.file);
    }
    for d in &mut f.declarations {
        d.file = norm(&d.file);
    }
    for r in &mut f.records {
        r.decl_file = norm(&r.decl_file);
    }
    for e in &mut f.enums {
        e.decl_file = norm(&e.decl_file);
    }
    for g in &mut f.globals {
        g.file = norm(&g.file);
    }
    for fn_ in &mut f.functions {
        fn_.file = norm(&fn_.file);
        if let Some(ref mut br) = fn_.body_range {
            br.file = norm(&br.file);
        }
    }
    for inc in &mut f.preprocessor.includes {
        inc.file = norm(&inc.file);
    }
    for m in &mut f.macros {
        m.file = norm(&m.file);
    }
    for d in &mut f.diagnostics {
        d.file = norm(&d.file);
    }
    f
}

/// Run the Carat Clang extractor plugin with the *child* process cwd set to
/// `ctx.work_dir` (never mutating the daemon's own cwd) so `carat_extract`'s
/// `norm_path` sees clean relative project paths (`ratelimit.c`,
/// `hdr/examples/ratelimit.h`). That guarantees `is_project_file()`,
/// `include_guard`, `header_conditionals`, `CARAT-PRIV-*`, `CARAT-COST-*`,
/// `CARAT-AUTH-*`, and `stage2_diff_files` `hdr_decls` all work identically to
/// repository-root CLI runs.
fn extract_in_work_dir(ctx: &RequestCtx, rel_file: &str, out_name: &str) -> Result<FactsDoc, String> {
    fs::create_dir_all(&ctx.facts_dir).map_err(|e| e.to_string())?;
    let out = ctx.facts_dir.join(out_name);
    let _ = fs::remove_file(&out);
    let plugin = &ctx.extractor_plugin;
    let plugin_arg = format!("-fplugin={plugin}");
    let pass_arg = format!("-fpass-plugin={plugin}");
    let mut cmd = Command::new(&ctx.analysis_cc);
    cmd.current_dir(&ctx.work_dir)
        .arg(crate::facts::STD)
        .args(ctx.include_args())
        .args(crate::facts::LINUX_POSIX)
        .args(crate::facts::DARWIN_FORTIFY)
        .arg("-O0")
        .args(crate::facts::GUARDS)
        .args(crate::facts::WARN_NO_WERROR)
        .arg(&plugin_arg)
        .arg(&pass_arg)
        .args(["-S", "-emit-llvm", "-o", "/dev/null", rel_file])
        .env("CARAT_FACTS_OUT", &out)
        .env("CARAT_INCLUDE", ctx.carat_include_env())
        .env("CARAT_INCLUDE_DIR", &ctx.include_dir)
        .env("CARAT_RUNTIME_DIR", &ctx.runtime_dir)
        .env("NIX_HARDENING_ENABLE", "")
        .env("NIX_CFLAGS_COMPILE", "")
        .env("NIX_LDFLAGS", "");
    let output = cmd.output().map_err(|e| format!("spawn clang: {e}"))?;
    if !out.exists() {
        return Err(format!(
            "extractor did not emit facts for {rel_file}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let text = fs::read_to_string(&out).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("parse facts: {e}"))
}

struct BoundedRead {
    bytes: Vec<u8>,
    sha256: String,
    overflowed: bool,
}

fn read_stream_bounded<R: Read>(mut reader: R, cap: usize, kill_flag: Arc<AtomicBool>) -> BoundedRead {
    let mut buf = [0u8; 8192];
    let mut collected = Vec::new();
    let mut hasher = Sha256::new();
    let mut total = 0usize;
    let mut overflowed = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                if total > cap {
                    overflowed = true;
                    kill_flag.store(true, Ordering::SeqCst);
                    break;
                }
                hasher.update(&buf[..n]);
                collected.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let digest = hasher.finalize();
    let mut sha256 = String::with_capacity(64);
    for b in digest {
        sha256.push_str(&format!("{b:02x}"));
    }
    BoundedRead {
        bytes: collected,
        sha256,
        overflowed,
    }
}

fn run_command_with_timeout(
    mut cmd: Command,
    timeout_ms: u64,
) -> Result<(bool, Option<i32>, String, String, bool), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn failed: {e}"))?;

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let overflow = Arc::new(AtomicBool::new(false));
    let o1 = overflow.clone();
    let o2 = overflow.clone();
    let t_out = thread::spawn(move || read_stream_bounded(stdout, MAX_WASM_OUTPUT_BYTES, o1));
    let t_err = thread::spawn(move || read_stream_bounded(stderr, MAX_WASM_OUTPUT_BYTES, o2));

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    let status = loop {
        if overflow.load(Ordering::SeqCst) {
            let _ = child.kill();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };

    let out_r = t_out.join().unwrap_or(BoundedRead {
        bytes: Vec::new(),
        sha256: sha256_hex(&[]),
        overflowed: false,
    });
    let err_r = t_err.join().unwrap_or(BoundedRead {
        bytes: Vec::new(),
        sha256: sha256_hex(&[]),
        overflowed: false,
    });
    let _ = out_r.overflowed || err_r.overflowed;
    let ok = status.map(|s| s.success()).unwrap_or(false) && !timed_out && !overflow.load(Ordering::SeqCst);
    Ok((
        ok,
        status.and_then(|s| s.code()),
        String::from_utf8_lossy(&out_r.bytes).into_owned(),
        String::from_utf8_lossy(&err_r.bytes).into_owned(),
        timed_out || overflow.load(Ordering::SeqCst),
    ))
}

fn compile_and_run_wasm(
    ctx: &RequestCtx,
    zig_global_cache: &Path,
    zig_local_cache: &Path,
    empty_home: &Path,
    cand_c: &Path,
    test_c: &Path,
    hdr_dir: &Path,
    hdr_parent: &Path,
    uses_tasks: bool,
    timeout_ms: u64,
    compile_timeout_ms: u64,
    wasm_fuel: u64,
    module: &str,
    strip_prefixes: &[String],
) -> (WasmResult, Vec<Diag>) {
    let mut diags = Vec::new();
    let work_dir = &ctx.work_dir;
    let cand_o = work_dir.join("cand.o");
    let test_o = work_dir.join("test.o");
    let out_wasm = work_dir.join("out.wasm");

    let mut base_inc = vec![
        "-I".to_string(),
        ctx.include_dir.clone(),
        "-I".to_string(),
        hdr_dir.to_string_lossy().into_owned(),
    ];
    if hdr_parent != hdr_dir {
        base_inc.push("-I".to_string());
        base_inc.push(hdr_parent.to_string_lossy().into_owned());
    }

    let make_zig = || -> Command {
        let mut c = Command::new(&ctx.zig);
        c.arg("cc")
            .args([
                "-target",
                "wasm32-wasi",
                "-std=c23",
                "-D_POSIX_C_SOURCE=200809L",
                "-O2",
            ])
            .env("HOME", empty_home)
            .env("ZIG_GLOBAL_CACHE_DIR", zig_global_cache)
            .env("ZIG_LOCAL_CACHE_DIR", zig_local_cache);
        if uses_tasks {
            c.arg("-DCARAT_PURE");
        }
        c.args(&base_inc);
        c
    };

    // Compile candidate.c and wasm_test.c as SEPARATE translation units (F4).
    let mut c1 = make_zig();
    c1.arg("-c").arg(cand_c).arg("-o").arg(&cand_o);
    match run_command_with_timeout(c1, compile_timeout_ms) {
        Ok((true, _, _, _, _)) => {}
        Ok((false, _, _, err, true)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-002",
                module,
                None,
                format!(
                    "wasm32-wasi compile timed out after {compile_timeout_ms}ms: {}",
                    strip_ephemeral_prefixes(err, strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Ok((false, _, _, err, false)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-001",
                module,
                None,
                format!(
                    "wasm32-wasi candidate compile failed: {}",
                    strip_ephemeral_prefixes(err.chars().take(1200).collect(), strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Err(e) => {
            diags.push(Diag::err("CARAT-GRADE-002", module, None, format!("zig spawn: {e}"), None));
            return (WasmResult::not_run(), diags);
        }
    }

    let mut c2 = make_zig();
    c2.arg("-c").arg(test_c).arg("-o").arg(&test_o);
    match run_command_with_timeout(c2, compile_timeout_ms) {
        Ok((true, _, _, _, _)) => {}
        Ok((false, _, _, err, true)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-002",
                module,
                None,
                format!(
                    "wasm32-wasi test compile timed out after {compile_timeout_ms}ms: {}",
                    strip_ephemeral_prefixes(err, strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Ok((false, _, _, err, false)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-001",
                module,
                None,
                format!(
                    "wasm32-wasi test compile failed: {}",
                    strip_ephemeral_prefixes(err.chars().take(1200).collect(), strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Err(e) => {
            diags.push(Diag::err("CARAT-GRADE-002", module, None, format!("zig spawn: {e}"), None));
            return (WasmResult::not_run(), diags);
        }
    }

    let mut objs = vec![cand_o, test_o];
    if uses_tasks {
        let task_o = work_dir.join("carat_task.o");
        let mut ct = make_zig();
        ct.arg("-c").arg(ctx.runtime_task_c()).arg("-o").arg(&task_o);
        match run_command_with_timeout(ct, compile_timeout_ms) {
            Ok((true, _, _, _, _)) => objs.push(task_o),
            Ok((false, _, _, err, _)) => {
                diags.push(Diag::err(
                    "CARAT-GRADE-001",
                    module,
                    None,
                    format!(
                        "wasm32-wasi runtime compile failed: {}",
                        strip_ephemeral_prefixes(err.chars().take(1200).collect(), strip_prefixes)
                    ),
                    None,
                ));
                return (WasmResult::not_run(), diags);
            }
            Err(e) => {
                diags.push(Diag::err("CARAT-GRADE-002", module, None, format!("zig spawn: {e}"), None));
                return (WasmResult::not_run(), diags);
            }
        }
    }

    let mut cl = Command::new(&ctx.zig);
    cl.arg("cc")
        .args(["-target", "wasm32-wasi", "-O2"])
        .env("HOME", empty_home)
        .env("ZIG_GLOBAL_CACHE_DIR", zig_global_cache)
        .env("ZIG_LOCAL_CACHE_DIR", zig_local_cache);
    for o in &objs {
        cl.arg(o);
    }
    cl.arg("-o").arg(&out_wasm);
    match run_command_with_timeout(cl, compile_timeout_ms) {
        Ok((true, _, _, _, _)) => {}
        Ok((false, _, _, err, true)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-002",
                module,
                None,
                format!(
                    "wasm32-wasi link timed out after {compile_timeout_ms}ms: {}",
                    strip_ephemeral_prefixes(err, strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Ok((false, _, _, err, false)) => {
            diags.push(Diag::err(
                "CARAT-GRADE-001",
                module,
                None,
                format!(
                    "wasm32-wasi link failed: {}",
                    strip_ephemeral_prefixes(err.chars().take(1200).collect(), strip_prefixes)
                ),
                None,
            ));
            return (WasmResult::not_run(), diags);
        }
        Err(e) => {
            diags.push(Diag::err("CARAT-GRADE-002", module, None, format!("zig link spawn: {e}"), None));
            return (WasmResult::not_run(), diags);
        }
    }

    // Execute under wasmtime 51 with full F1/F2 isolation flags.
    let mut wt = Command::new(&ctx.wasmtime);
    wt.arg("run")
        .arg("-W")
        .arg(format!("fuel={wasm_fuel}"))
        .arg("-W")
        .arg(format!("timeout={timeout_ms}ms"))
        .arg("-W")
        .arg(format!("max-memory-size={WASM_MAX_MEMORY_BYTES}"))
        .arg("-W")
        .arg(format!("max-wasm-stack={WASM_MAX_STACK_BYTES}"))
        .arg("-W")
        .arg("relaxed-simd-deterministic=y")
        .arg("-S")
        .arg("inherit-stdin=n")
        .arg("-S")
        .arg("inherit-env=n")
        .arg("-S")
        .arg("inherit-network=n")
        .arg("-S")
        .arg("tcp=n")
        .arg("-S")
        .arg("udp=n")
        .arg("-S")
        .arg("http=n")
        .arg("-S")
        .arg("allow-ip-name-lookup=n")
        .arg(&out_wasm)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child: Child = match wt.spawn() {
        Ok(c) => c,
        Err(e) => {
            diags.push(Diag::err("CARAT-GRADE-002", module, None, format!("wasmtime spawn: {e}"), None));
            return (WasmResult::not_run(), diags);
        }
    };

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let overflow = Arc::new(AtomicBool::new(false));
    let o1 = overflow.clone();
    let o2 = overflow.clone();
    let t_out = thread::spawn(move || read_stream_bounded(stdout, MAX_WASM_OUTPUT_BYTES, o1));
    let t_err = thread::spawn(move || read_stream_bounded(stderr, MAX_WASM_OUTPUT_BYTES, o2));

    let watchdog_deadline = Instant::now() + Duration::from_millis(timeout_ms + 500);
    let mut watchdog_fired = false;
    let status = loop {
        if overflow.load(Ordering::SeqCst) {
            let _ = child.kill();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= watchdog_deadline {
                    watchdog_fired = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break None,
        }
    };

    let out_r = t_out.join().unwrap_or(BoundedRead {
        bytes: Vec::new(),
        sha256: sha256_hex(&[]),
        overflowed: false,
    });
    let err_r = t_err.join().unwrap_or(BoundedRead {
        bytes: Vec::new(),
        sha256: sha256_hex(&[]),
        overflowed: false,
    });
    let stderr_str = String::from_utf8_lossy(&err_r.bytes).into_owned();
    let fuel_exhausted = stderr_str.contains("all fuel consumed");
    let timed_out = watchdog_fired
        || stderr_str.contains("epoch deadline")
        || stderr_str.to_ascii_lowercase().contains("timeout");
    let cap_exceeded = out_r.overflowed || err_r.overflowed || overflow.load(Ordering::SeqCst);
    let exit_code = status.and_then(|s| s.code());

    let res = WasmResult {
        ran: true,
        exit_code,
        stdout_sha256: if out_r.overflowed {
            None
        } else {
            Some(out_r.sha256)
        },
        timed_out,
        fuel_exhausted,
    };

    if cap_exceeded {
        diags.push(Diag::err(
            "CARAT-GRADE-002",
            module,
            None,
            format!("wasm32-wasi output exceeded {MAX_WASM_OUTPUT_BYTES} byte cap"),
            None,
        ));
    } else if fuel_exhausted {
        diags.push(Diag::err(
            "CARAT-GRADE-002",
            module,
            None,
            format!("wasm32-wasi fuel exhausted (cap={wasm_fuel})"),
            None,
        ));
    } else if timed_out {
        diags.push(Diag::err(
            "CARAT-GRADE-002",
            module,
            None,
            format!("wasm32-wasi timed out after {timeout_ms}ms"),
            None,
        ));
    } else if !status.map(|s| s.success()).unwrap_or(false) {
        let msg = strip_ephemeral_prefixes(
            stderr_str.chars().take(800).collect::<String>().trim().to_string(),
            strip_prefixes,
        );
        let detail = if msg.is_empty() {
            format!("wasm32-wasi exited with code {exit_code:?}")
        } else {
            format!("wasm32-wasi failed (exit {exit_code:?}): {msg}")
        };
        diags.push(Diag::err("CARAT-GRADE-001", module, None, detail, None));
    }

    (res, diags)
}

pub fn grade_request_line(
    line: &[u8],
    cfg: &CaratConfig,
    zig_global_cache: &Path,
) -> GradeResponse {
    let t0 = Instant::now();
    if line.len() > MAX_REQUEST_BYTES {
        return error_response(
            None,
            "request",
            "CARAT-GRADE-002",
            format!("request line exceeds {MAX_REQUEST_BYTES} bytes"),
            None,
            t0,
        );
    }
    let req: GradeRequest = match serde_json::from_slice(line) {
        Ok(r) => r,
        Err(e) => {
            return error_response(
                None,
                "request",
                "CARAT-GRADE-002",
                format!("malformed request JSON: {e}"),
                None,
                t0,
            );
        }
    };
    grade_request(&req, cfg, zig_global_cache, t0)
}

pub fn grade_request(
    req: &GradeRequest,
    cfg: &CaratConfig,
    zig_global_cache: &Path,
    t0: Instant,
) -> GradeResponse {
    let cand_sha = sha256_hex(req.candidate_c.as_bytes());
    let (timeout_ms, compile_timeout_ms, wasm_fuel) = match validate_request(req) {
        Ok(v) => v,
        Err(msg) => {
            return error_response(
                Some(req.id.clone()),
                if is_valid_module_ident(&req.module) {
                    &req.module
                } else {
                    "request"
                },
                "CARAT-GRADE-002",
                msg,
                Some(cand_sha),
                t0,
            );
        }
    };

    // Pre-compile C23 #embed guard (F4).
    if contains_c23_embed(&req.candidate_c) {
        return error_response(
            Some(req.id.clone()),
            &req.module,
            "CARAT-GRADE-002",
            "forbidden C23 #embed directive in candidate_c".to_string(),
            Some(cand_sha),
            t0,
        );
    }
    if let Some(ref tc) = req.wasm_test_c {
        if contains_c23_embed(tc) {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                "forbidden C23 #embed directive in wasm_test_c".to_string(),
                Some(cand_sha),
                t0,
            );
        }
    }

    let canon_root = match fs::canonicalize(&cfg.datum_root) {
        Ok(p) => p,
        Err(e) => {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                format!("cannot canonicalize datum_root: {e}"),
                Some(cand_sha),
                t0,
            );
        }
    };
    let canon_include_dir = match fs::canonicalize(&cfg.include_dir) {
        Ok(p) => p,
        Err(e) => {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                format!("cannot canonicalize include_dir: {e}"),
                Some(cand_sha),
                t0,
            );
        }
    };

    let work_guard = match TempDirGuard::new("carat-grade") {
        Ok(g) => g,
        Err(e) => {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                e,
                Some(cand_sha),
                t0,
            );
        }
    };
    let work_dir = work_guard.path().to_path_buf();
    let canon_work_dir = fs::canonicalize(&work_dir).unwrap_or_else(|_| work_dir.clone());
    let hdr_dir = work_dir.join("hdr");
    let facts_dir = work_dir.join("facts");
    let spec_dir = work_dir.join("spec");
    let zig_local = work_dir.join("zig-local");
    let empty_home = work_dir.join("home");
    for d in [&hdr_dir, &facts_dir, &spec_dir, &zig_local, &empty_home] {
        if let Err(e) = fs::create_dir_all(d) {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                format!("mkdir {}: {e}", d.display()),
                Some(cand_sha),
                t0,
            );
        }
    }
    let canon_hdr_dir = fs::canonicalize(&hdr_dir).unwrap_or_else(|_| hdr_dir.clone());

    // Transitive read-only header staging (F7).
    let staged_hdr = match stage_headers_transitive(
        &canon_root,
        &canon_include_dir,
        &req.datum_header,
        &hdr_dir,
    ) {
        Ok(p) => p,
        Err(e) => {
            return error_response(
                Some(req.id.clone()),
                &req.module,
                "CARAT-GRADE-002",
                e,
                Some(cand_sha),
                t0,
            );
        }
    };
    let hdr_parent = staged_hdr.parent().unwrap_or(&hdr_dir).to_path_buf();

    // Stage candidate as <module>.c so module name & privacy stem match.
    let cand_c = work_dir.join(format!("{}.c", req.module));
    if let Err(e) = fs::write(&cand_c, req.candidate_c.as_bytes()) {
        return error_response(
            Some(req.id.clone()),
            &req.module,
            "CARAT-GRADE-002",
            format!("write candidate: {e}"),
            Some(cand_sha),
            t0,
        );
    }

    let mut include_dirs = vec![
        canon_include_dir.to_string_lossy().into_owned(),
        canon_hdr_dir.to_string_lossy().into_owned(),
    ];
    let canon_hdr_parent = fs::canonicalize(&hdr_parent).unwrap_or_else(|_| hdr_parent.clone());
    let hp_str = canon_hdr_parent.to_string_lossy().into_owned();
    if !include_dirs.iter().any(|d| d == &hp_str) {
        include_dirs.push(hp_str);
    }

    let ctx = RequestCtx {
        work_dir: canon_work_dir.clone(),
        facts_dir,
        spec_dir,
        include_dirs: include_dirs.clone(),
        include_dir: canon_include_dir.to_string_lossy().into_owned(),
        runtime_dir: cfg.runtime_dir.clone(),
        ledger_path: canon_work_dir.join("no_ledger.json"),
        small_cap: req.small_cap,
        no_facts_cache: true,
        analysis_cc: cfg.analysis_cc.clone(),
        extractor_plugin: cfg.extractor_plugin.clone(),
        cbmc: cfg.cbmc.clone(),
        zig: cfg.zig.clone(),
        wasmtime: cfg.wasmtime.clone(),
        datum_root: canon_root.clone(),
    };

    let work_prefixes = vec![
        format!("{}/", canon_work_dir.display()),
        format!("{}/", work_dir.display()),
    ];
    let hdr_prefixes = vec![
        format!("{}/", canon_hdr_dir.display()),
        format!("{}/", hdr_dir.display()),
    ];
    let inc_prefixes = vec![format!("{}/", canon_include_dir.display())];
    let mut strip_prefixes = Vec::new();
    strip_prefixes.extend(hdr_prefixes.iter().cloned());
    strip_prefixes.extend(work_prefixes.iter().cloned());
    strip_prefixes.push(format!("{}/", std::env::temp_dir().display()));
    strip_prefixes.push(canon_hdr_dir.to_string_lossy().into_owned());
    strip_prefixes.push(canon_work_dir.to_string_lossy().into_owned());
    strip_prefixes.push(canon_root.to_string_lossy().into_owned());

    // Extract carat.facts/1 for the candidate with child cwd = work_dir.
    let cand_rel = format!("{}.c", req.module);
    let facts = match extract_in_work_dir(&ctx, &cand_rel, "candidate.facts.json") {
        Ok(f) => f,
        Err(e) => {
            let msg = strip_ephemeral_prefixes(e, &strip_prefixes);
            let d = Diag::err("CARAT-GRADE-001", &req.module, None, msg, None);
            return finalize_response(
                Some(req.id.clone()),
                false,
                Some(cand_sha),
                None,
                WasmResult::not_run(),
                vec![d],
                t0,
            );
        }
    };

    // Validate resolved preprocessor includes (F4).
    if let Err(e) = validate_resolved_includes(
        &facts,
        &canon_work_dir,
        &canon_include_dir,
        &canon_hdr_dir,
    ) {
        return error_response(
            Some(req.id.clone()),
            &req.module,
            "CARAT-GRADE-002",
            e,
            Some(cand_sha),
            t0,
        );
    }

    let datum_hash = facts.datum.hash.clone();
    if let Some(ref expected) = req.expected_datum_hash {
        if datum_hash.as_deref() != Some(expected.as_str()) {
            let got = datum_hash.clone().unwrap_or_else(|| "none".to_string());
            return finalize_response(
                Some(req.id.clone()),
                true,
                Some(cand_sha),
                datum_hash,
                WasmResult::not_run(),
                vec![Diag::err(
                    "CARAT-GRADE-002",
                    &req.module,
                    None,
                    format!("datum_hash mismatch: expected {expected}, got {got}"),
                    None,
                )],
                t0,
            );
        }
    }

    // Run full in-process Carat static judge.
    let norm_facts = normalize_facts_for_check(&facts, &work_prefixes, &hdr_prefixes, &inc_prefixes);
    let mut diagnostics = check_program_with_ctx(&ctx, &[norm_facts]);
    for d in &mut diagnostics {
        d.message = strip_ephemeral_prefixes(d.message.clone(), &strip_prefixes);
        if let Some(ref p) = d.patch {
            d.patch = Some(strip_ephemeral_prefixes(p.clone(), &strip_prefixes));
        }
    }

    let uses_tasks = facts
        .preprocessor
        .includes
        .iter()
        .any(|i| i.target == "carat_task.h");

    // Capability-isolated wasm32-wasi execution.
    let wasm_res = if matches!(req.mode.as_str(), "wasm" | "full") {
        let test_src = req.wasm_test_c.as_deref().unwrap_or("");
        let test_c = canon_work_dir.join("_carat_wasm_test.c");
        if let Err(e) = fs::write(&test_c, test_src.as_bytes()) {
            diagnostics.push(Diag::err(
                "CARAT-GRADE-002",
                &req.module,
                None,
                format!("write wasm test: {e}"),
                None,
            ));
            WasmResult::not_run()
        } else {
            let (wr, mut wd) = compile_and_run_wasm(
                &ctx,
                zig_global_cache,
                &zig_local,
                &empty_home,
                &cand_c,
                &test_c,
                &canon_hdr_dir,
                &canon_hdr_parent,
                uses_tasks,
                timeout_ms,
                compile_timeout_ms,
                wasm_fuel,
                &req.module,
                &strip_prefixes,
            );
            diagnostics.append(&mut wd);
            wr
        }
    } else {
        WasmResult::not_run()
    };

    // Native Stage-2 differential witness check (F3/F8).
    if matches!(req.mode.as_str(), "spec_diff" | "full") {
        let ref_rel = req.reference_c.as_deref().unwrap();
        match open_confined_file(&canon_root, Path::new(ref_rel)) {
            Ok((_canon_ref, mut rf)) => {
                let mut ref_bytes = Vec::new();
                if let Err(e) = rf.read_to_end(&mut ref_bytes) {
                    diagnostics.push(Diag::err(
                        "CARAT-GRADE-002",
                        &req.module,
                        None,
                        format!("read reference_c: {e}"),
                        None,
                    ));
                } else {
                    let ref_dir = canon_work_dir.join("_ref");
                    let _ = fs::create_dir_all(&ref_dir);
                    let ref_c = ref_dir.join(format!("{}.c", req.module));
                    if let Err(e) = fs::write(&ref_c, &ref_bytes) {
                        diagnostics.push(Diag::err(
                            "CARAT-GRADE-002",
                            &req.module,
                            None,
                            format!("stage reference_c: {e}"),
                            None,
                        ));
                    } else {
                        let ref_rel_staged = format!("_ref/{}.c", req.module);
                        match extract_in_work_dir(&ctx, &ref_rel_staged, "reference.facts.json") {
                            Ok(ref_facts) => {
                                let ref_mod = facts_to_module(ref_facts);
                                let mut spec_ctx = ctx.clone();
                                spec_ctx.datum_root = canon_work_dir.clone();
                                let res = spec_diff::stage2_diff_files(
                                    &ref_mod,
                                    &ref_c,
                                    &cand_c,
                                    &spec_ctx,
                                );
                                match res.get("verdict").and_then(|v| v.as_str()) {
                                    Some("gap") => {
                                        let fn_name = res.get("fn").and_then(|v| v.as_str());
                                        let witness = res
                                            .get("witness")
                                            .cloned()
                                            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
                                        let msg = format!(
                                            "{} diverges from reference habit (Stage-2 witness)",
                                            fn_name.unwrap_or(&req.module)
                                        );
                                        diagnostics.push(Diag::with_witness(
                                            "CARAT-SPEC-001",
                                            &req.module,
                                            fn_name,
                                            msg,
                                            None,
                                            witness,
                                        ));
                                    }
                                    Some("clear") => {}
                                    _ => {
                                        let why = res
                                            .get("why")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("stage2 differential check did not complete");
                                        if !why.contains("no supported public fns") {
                                            let clean_why = strip_ephemeral_prefixes(
                                                why.to_string(),
                                                &strip_prefixes,
                                            );
                                            diagnostics.push(Diag::err(
                                                "CARAT-GRADE-001",
                                                &req.module,
                                                None,
                                                format!("stage2 inconclusive: {clean_why}"),
                                                None,
                                            ));
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                let clean = strip_ephemeral_prefixes(e, &strip_prefixes);
                                diagnostics.push(Diag::err(
                                    "CARAT-GRADE-002",
                                    &req.module,
                                    None,
                                    format!("reference facts extraction failed: {clean}"),
                                    None,
                                ));
                            }
                        }
                    }
                }
            }
            Err(e) => {
                diagnostics.push(Diag::err(
                    "CARAT-GRADE-002",
                    &req.module,
                    None,
                    format!("invalid reference_c: {e}"),
                    None,
                ));
            }
        }
    }

    finalize_response(
        Some(req.id.clone()),
        false,
        Some(cand_sha),
        datum_hash,
        wasm_res,
        diagnostics,
        t0,
    )
}

enum LineRead {
    Line(Vec<u8>),
    TooLong,
    Eof,
}

fn read_bounded_ndjson_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<LineRead, String> {
    let mut out = Vec::new();
    let mut too_long = false;
    loop {
        let avail = match reader.fill_buf() {
            Ok([]) => {
                if out.is_empty() && !too_long {
                    return Ok(LineRead::Eof);
                }
                return if too_long {
                    Ok(LineRead::TooLong)
                } else {
                    Ok(LineRead::Line(out))
                };
            }
            Ok(buf) => buf,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("read error: {e}")),
        };
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            if !too_long {
                if out.len() + pos > max_bytes {
                    too_long = true;
                } else {
                    out.extend_from_slice(&avail[..pos]);
                }
            }
            reader.consume(pos + 1);
            return if too_long {
                Ok(LineRead::TooLong)
            } else {
                Ok(LineRead::Line(out))
            };
        } else {
            let n = avail.len();
            if !too_long {
                if out.len() + n > max_bytes {
                    too_long = true;
                    out.clear();
                } else {
                    out.extend_from_slice(avail);
                }
            }
            reader.consume(n);
        }
    }
}

fn serve_stream<R: Read, W: Write>(
    reader: R,
    mut writer: W,
    cfg: &CaratConfig,
    zig_global_cache: &Path,
) -> Result<(), String> {
    let mut br = BufReader::new(reader);
    loop {
        if SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }
        match read_bounded_ndjson_line(&mut br, MAX_REQUEST_BYTES)? {
            LineRead::Eof => break,
            LineRead::TooLong => {
                let resp = error_response(
                    None,
                    "request",
                    "CARAT-GRADE-002",
                    format!("request line exceeds {MAX_REQUEST_BYTES} bytes"),
                    None,
                    Instant::now(),
                );
                let json = serde_json::to_string(&resp).unwrap();
                writeln!(writer, "{json}").map_err(|e| format!("write error: {e}"))?;
                writer.flush().map_err(|e| format!("flush error: {e}"))?;
            }
            LineRead::Line(bytes) => {
                if bytes.iter().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                let resp = grade_request_line(&bytes, cfg, zig_global_cache);
                let json = serde_json::to_string(&resp).unwrap();
                writeln!(writer, "{json}").map_err(|e| format!("write error: {e}"))?;
                writer.flush().map_err(|e| format!("flush error: {e}"))?;
            }
        }
    }
    Ok(())
}

fn prepare_socket_path(sock_path: &Path) -> Result<(), String> {
    let len = sock_path.as_os_str().len();
    if len == 0 || len > MAX_SUN_LEN {
        return Err(format!(
            "socket path length {len} exceeds SUN_LEN bound ({MAX_SUN_LEN})"
        ));
    }
    if let Some(parent) = sock_path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            let mut db = DirBuilder::new();
            db.recursive(true).mode(0o700);
            db.create(parent)
                .map_err(|e| format!("create socket parent {}: {e}", parent.display()))?;
        }
    }
    match fs::symlink_metadata(sock_path) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err(format!(
                    "refusing to bind over symlink '{}'",
                    sock_path.display()
                ));
            }
            if !ft.is_socket() {
                return Err(format!(
                    "refusing to remove non-socket file '{}'",
                    sock_path.display()
                ));
            }
            fs::remove_file(sock_path)
                .map_err(|e| format!("remove stale socket '{}': {e}", sock_path.display()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("stat socket '{}': {e}", sock_path.display())),
    }
    Ok(())
}

pub fn run_grade(_opts: &ParsedOpts, rest: &[String]) -> Result<i32, String> {
    if rest.len() != 1 {
        return Err("usage: carat grade [--datum-root <dir>] <request.json>".to_string());
    }
    let cfg = CaratConfig::get();
    let zig_cache = TempDirGuard::new("carat-zig-cache")?;
    let req_bytes = fs::read(&rest[0]).map_err(|e| format!("read {}: {e}", rest[0]))?;
    let resp = grade_request_line(&req_bytes, cfg, zig_cache.path());
    println!("{}", serde_json::to_string(&resp).unwrap());
    Ok(if resp.verdict == "pass" { 0 } else { 1 })
}

pub fn run_daemon(opts: &ParsedOpts) -> Result<i32, String> {
    let cfg = CaratConfig::get();
    install_shutdown_handlers();
    let zig_cache = TempDirGuard::new("carat-zig-cache")?;

    if let Some(ref sock) = opts.socket {
        let sock_path = PathBuf::from(sock);
        prepare_socket_path(&sock_path)?;
        let listener = UnixListener::bind(&sock_path)
            .map_err(|e| format!("bind socket '{}': {e}", sock_path.display()))?;
        let _guard = SocketGuard(sock_path.clone());
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod 0600 '{}': {e}", sock_path.display()))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set_nonblocking: {e}"))?;

        while !SHUTDOWN.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _addr)) => {
                    let _ = stream.set_nonblocking(false);
                    let Ok(write_stream) = stream.try_clone() else {
                        continue;
                    };
                    if let Err(e) = serve_stream(stream, write_stream, cfg, zig_cache.path()) {
                        eprintln!("carat daemon client error: {e}");
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    eprintln!("carat daemon accept error: {e}");
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        Ok(0)
    } else {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        serve_stream(stdin.lock(), stdout.lock(), cfg, zig_cache.path())?;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg(root: &Path) -> CaratConfig {
        CaratConfig {
            build_dir: root.join("build"),
            ledger_path: root.join("ledger.json"),
            lockfile_path: root.join("datum.lock"),
            include_dirs: vec![root.join("include").to_string_lossy().into_owned()],
            include_dir: root.join("include").to_string_lossy().into_owned(),
            runtime_dir: root.join("src").to_string_lossy().into_owned(),
            analysis_cc: "clang".to_string(),
            extractor_plugin: "plugin.so".to_string(),
            cbmc: "cbmc".to_string(),
            zig: "zig".to_string(),
            wasmtime: "wasmtime".to_string(),
            datum_root: root.to_path_buf(),
            spec_small_cap: None,
        }
    }

    #[test]
    fn validate_request_checks_bounds_and_required_mode_fields() {
        let base = GradeRequest {
            schema: REQUEST_SCHEMA.to_string(),
            id: "r1".to_string(),
            module: "ratelimit".to_string(),
            datum_header: "examples/ratelimit.h".to_string(),
            candidate_c: "int x;".to_string(),
            mode: "check".to_string(),
            reference_c: None,
            wasm_test_c: None,
            expected_datum_hash: Some("0123456789abcdef".to_string()),
            small_cap: Some(4),
            timeout_ms: Some(1000),
            compile_timeout_ms: Some(5000),
            wasm_fuel: Some(1000),
        };
        assert!(validate_request(&base).is_ok());

        let mut bad = base.clone();
        bad.mode = "wasm".to_string();
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.mode = "spec_diff".to_string();
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.module = "1bad".to_string();
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.datum_header = "../secret.h".to_string();
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.small_cap = Some(0);
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.small_cap = Some(4097);
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.wasm_fuel = Some(500_000_001);
        assert!(validate_request(&bad).is_err());

        let mut bad = base.clone();
        bad.expected_datum_hash = Some("ABCDEF0123456789".to_string());
        assert!(validate_request(&bad).is_err());
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_request_keys() {
        let json = r#"{"schema":"carat.grade.request/1","id":"r1","module":"ratelimit","datum_header":"examples/ratelimit.h","candidate_c":"","mode":"check","evil":true}"#;
        assert!(serde_json::from_str::<GradeRequest>(json).is_err());
    }

    #[test]
    fn embed_guard_catches_splices_and_comments() {
        assert!(contains_c23_embed("#embed \"/etc/passwd\"\n"));
        assert!(contains_c23_embed("#em\\\nbed \"/etc/passwd\"\n"));
        assert!(contains_c23_embed("# /* sneaky */ embed \"/etc/passwd\"\n"));
        assert!(!contains_c23_embed("/* #embed \"ok\" */\nint x = 1;\n"));
        assert!(!contains_c23_embed("const char *s = \"#embed \\\"ok\\\"\";\n"));
    }

    #[test]
    fn confined_open_rejects_traversal_and_escaping_symlink() {
        let td = TempDirGuard::new("carat-g1-confine").unwrap();
        let outside = TempDirGuard::new("carat-g1-outside").unwrap();
        let secret = outside.path().join("secret.h");
        fs::write(&secret, "/* secret */").unwrap();
        let root = td.path();
        let link = root.join("escape.h");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let canon = fs::canonicalize(root).unwrap();

        assert!(open_confined_file(&canon, Path::new("../secret.h")).is_err());
        assert!(open_confined_file(&canon, Path::new("/etc/passwd")).is_err());
        assert!(open_confined_file(&canon, Path::new("escape.h")).is_err());
    }

    #[test]
    fn oversized_ndjson_line_emits_error_and_daemon_survives() {
        let td = TempDirGuard::new("carat-g1-ndjson").unwrap();
        let cfg = test_cfg(td.path());
        let mut stream = vec![b'a'; MAX_REQUEST_BYTES + 100];
        stream.push(b'\n');
        stream.extend_from_slice(br#"{"bad":true}"#);
        stream.push(b'\n');

        let mut out = Vec::new();
        serve_stream(&stream[..], &mut out, &cfg, td.path()).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);

        let v0: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v0["verdict"], "error");
        assert!(v0["id"].is_null());
        assert!(v0["candidate_sha256"].is_null());
        assert_eq!(v0["reward"], 0.0);
        assert_eq!(v0["diagnostics"][0]["code"], "CARAT-GRADE-002");

        let v1: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(v1["verdict"], "error");
        assert_eq!(v1["diagnostics"][0]["code"], "CARAT-GRADE-002");
    }

    #[test]
    fn binary_reward_is_strictly_one_on_pass_else_zero() {
        assert_eq!(compute_reward("pass"), (true, 1.0));
        assert_eq!(compute_reward("fail"), (false, 0.0));
        assert_eq!(compute_reward("error"), (false, 0.0));
    }

    #[test]
    fn uds_prepare_rejects_sun_len_and_symlink() {
        let long = PathBuf::from(format!("/tmp/{}.sock", "x".repeat(MAX_SUN_LEN)));
        assert!(prepare_socket_path(&long).is_err());

        let td = TempDirGuard::new("carat-g1-uds").unwrap();
        let target = td.path().join("target");
        fs::write(&target, "x").unwrap();
        let sym = td.path().join("s.sock");
        std::os::unix::fs::symlink(&target, &sym).unwrap();
        assert!(prepare_socket_path(&sym).is_err());
        assert!(prepare_socket_path(&target).is_err());
    }
}
