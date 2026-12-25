use rayon::prelude::*;
use serde::Deserialize;
use std::fs;
use crate::config::{CaratConfig, RequestCtx};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

pub const STD: &str = "-std=c23";
pub const GUARDS: &[&str] = &[
    "-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow",
    "-fsanitize-trap=all",
];
#[cfg(target_os = "linux")]
pub const LINUX_POSIX: &[&str] = &["-D_DEFAULT_SOURCE"];
#[cfg(not(target_os = "linux"))]
pub const LINUX_POSIX: &[&str] = &[];
#[cfg(target_os = "macos")]
pub const DARWIN_FORTIFY: &[&str] = &["-D_FORTIFY_SOURCE=0"];
#[cfg(not(target_os = "macos"))]
pub const DARWIN_FORTIFY: &[&str] = &[];

pub const WARN_NO_WERROR: &[&str] = &[
    "-Wall",
    "-Wextra",
    "-Wconversion",
    "-Wshadow",
    "-Wstrict-prototypes",
    "-Wmissing-prototypes",
    "-Wold-style-definition",
    "-pedantic",
    "-Wno-gnu-statement-expression-from-macro-expansion",
];

#[derive(Debug, Clone, Deserialize)]
pub struct TypeRef {
    pub written: String,
    pub canonical: String,
    #[serde(default)]
    pub is_pointer: bool,
    #[serde(default)]
    pub is_const: bool,
    #[serde(default)]
    pub is_volatile: bool,
    #[serde(default)]
    pub record_id: Option<String>,
    pub pointee_const: Option<bool>,
    #[serde(default)]
    pub enum_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CallbackArg {
    pub fn_name: Option<String>,
    #[serde(rename = "fn")]
    pub fn_: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CallSite {
    pub callee: String,
    pub line: u64,
    pub in_loop: bool,
    pub const_len: Option<bool>,
    pub size_arg_has_nonconst_mul: bool,
    pub realloc_self_assign: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CastFact {
    pub expr_kind: String,
    pub cast_kind: String,
    pub from: TypeRef,
    pub to: TypeRef,
    pub line: u64,
    #[serde(default)]
    pub from_is_zero_literal: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InitFact {
    pub kind: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub line: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParamFact {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub array_len: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BodyRange {
    pub file: String,
    pub start_line: u64,
    pub start_col: u64,
    pub end_line: u64,
}

/// One LLVM atomic instruction in a function body, in the order the IR walk
/// met it. `failure_ordering` is present only on a compare-exchange.
#[derive(Debug, Clone, Deserialize)]
pub struct AtomicOpFact {
    pub op: String,
    pub ordering: String,
    #[serde(default)]
    pub failure_ordering: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FnFact {
    pub key: String,
    pub name: String,
    pub file: String,
    pub linkage: String,
    pub defined: bool,
    pub annotations: Vec<String>,
    pub return_type: TypeRef,
    pub params: Vec<ParamFact>,
    pub calls: Vec<CallSite>,
    pub fn_refs: Vec<String>,
    pub indirect_calls: u64,
    pub atomics: u64,
    #[serde(default)]
    pub atomic_ops: Vec<AtomicOpFact>,
    pub trap_sites: u64,
    pub variable_copies: u64,
    pub inline_asm: u64,
    pub dyn_stack_allocs: u64,
    pub complexity: u64,
    pub body_range: Option<BodyRange>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeclFact {
    pub name: String,
    pub file: String,
    pub line: u64,
    pub linkage: String,
    pub return_type: TypeRef,
    pub params: Vec<TypeRef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NodeKindFact {
    pub kind: String,
    pub line: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemberAccessFact {
    pub field: String,
    pub record_id: String,
    pub record_name: Option<String>,
    pub base_type: TypeRef,
    pub line: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalVarFact {
    pub name: String,
    pub storage: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub has_init: bool,
    pub line: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NullMacroUse {
    pub line: u64,
    pub file: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BodyFact {
    #[serde(rename = "fn")]
    pub fn_name: String,
    pub file: String,
    pub node_kinds: Vec<NodeKindFact>,
    pub casts: Vec<CastFact>,
    pub member_accesses: Vec<MemberAccessFact>,
    pub inits: Vec<InitFact>,
    pub local_vars: Vec<LocalVarFact>,
    pub null_macro_uses: Vec<NullMacroUse>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FieldFact {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub is_private: bool,
    pub array_len: Option<String>,
    pub offset_bytes: Option<u64>,
    #[serde(default)]
    pub element_type: Option<TypeRef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordFact {
    pub id: String,
    pub name: Option<String>,
    #[serde(default)]
    pub typedef_names: Option<Vec<String>>,
    pub tag: String,
    pub is_anonymous: bool,
    pub decl_file: String,
    #[serde(default)]
    pub enclosing_fn: Option<String>,
    pub fields: Vec<FieldFact>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub align_bytes: u64,
    #[serde(default)]
    pub padding_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnumVariantFact {
    pub name: String,
    pub value: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnumFact {
    pub id: String,
    pub name: Option<String>,
    #[serde(default)]
    pub typedef_names: Vec<String>,
    pub decl_file: String,
    pub decl_line: u64,
    pub size_bytes: u64,
    pub is_signed: bool,
    pub underlying_type: TypeRef,
    #[serde(default)]
    pub variants: Vec<EnumVariantFact>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GlobalFact {
    pub name: String,
    pub file: String,
    pub line: u64,
    pub linkage: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    pub has_init: bool,
    pub fn_refs: Vec<String>,
    pub casts: Vec<CastFact>,
    pub inits: Vec<InitFact>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatumItem {
    pub key: String,
    pub hash: String,
    pub canonical: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatumFact {
    pub header: Option<String>,
    pub hash: Option<String>,
    pub items: Vec<DatumItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MacroFact {
    pub name: String,
    pub file: String,
    pub line: u64,
    pub is_function_like: bool,
    pub params: Vec<String>,
    pub variadic: bool,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IncludeFact {
    pub file: String,
    pub line: u64,
    pub target: String,
    pub is_angled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FeatureTestMacro {
    pub name: String,
    pub file: String,
    pub line: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PreprocessorFact {
    pub include_guard: bool,
    pub header_conditionals: u64,
    pub includes: Vec<IncludeFact>,
    pub feature_test_macros: Vec<FeatureTestMacro>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LawClaim {
    pub name: String,
    pub status: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GeneratorClaim {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClaimsFact {
    pub evidence_floor: Option<String>,
    pub laws: Vec<LawClaim>,
    pub invariants: Vec<String>,
    pub totals: Vec<String>,
    pub generators: Vec<GeneratorClaim>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiagnosticFact {
    pub severity: String,
    pub message: String,
    pub file: String,
    pub line: u64,
    pub flag: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactsDoc {
    pub schema: String,
    pub module: String,
    pub file: String,
    #[serde(default)]
    pub header: Option<String>,
    pub habit_hash: String,
    pub functions: Vec<FnFact>,
    pub declarations: Vec<DeclFact>,
    pub bodies: Vec<BodyFact>,
    pub records: Vec<RecordFact>,
    #[serde(default)]
    pub enums: Vec<EnumFact>,
    pub globals: Vec<GlobalFact>,
    pub datum: DatumFact,
    pub macros: Vec<MacroFact>,
    pub preprocessor: PreprocessorFact,
    pub claims: ClaimsFact,
    pub diagnostics: Vec<DiagnosticFact>,
}

pub fn facts_path_for_with_ctx(ctx: &RequestCtx, file: &str) -> String {
    ctx.facts_path_for(file).to_string_lossy().into_owned()
}

pub fn facts_path_for(file: &str) -> String {
    let ctx = RequestCtx::from_config(CaratConfig::get());
    facts_path_for_with_ctx(&ctx, file)
}

fn mtime_ns(p: &str) -> u128 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn facts_fresh_with_ctx(ctx: &RequestCtx, file: &str, out_path: &str) -> Option<FactsDoc> {
    if ctx.no_facts_cache || !Path::new(out_path).exists() {
        return None;
    }
    let out_m = mtime_ns(out_path);
    let dylib_m = mtime_ns(&ctx.extractor_plugin);
    if out_m == 0 || dylib_m == 0 || out_m < dylib_m || out_m < mtime_ns(file) {
        return None;
    }
    let text = fs::read_to_string(out_path).ok()?;
    let doc: FactsDoc = serde_json::from_str(&text).ok()?;
    if doc.schema != "carat.facts/1" {
        return None;
    }
    if let Some(ref hdr) = doc.header {
        if out_m < mtime_ns(hdr) {
            return None;
        }
    }
    let fdir = Path::new(file).parent().unwrap_or_else(|| Path::new(""));
    let mut dirs: Vec<&Path> = ctx
        .include_dirs
        .iter()
        .map(|s| Path::new(s.as_str()))
        .collect();
    dirs.push(fdir);
    for inc in &doc.preprocessor.includes {
        for d in &dirs {
            let p: PathBuf = d.join(&inc.target);
            if p.exists() {
                if let Some(ps) = p.to_str() {
                    if out_m < mtime_ns(ps) {
                        return None;
                    }
                }
            }
        }
    }
    Some(doc)
}

pub fn extract_one_with_ctx(ctx: &RequestCtx, file: &str, is_header: bool) -> Result<FactsDoc, String> {
    let out = facts_path_for_with_ctx(ctx, file);
    if !is_header {
        if let Some(doc) = facts_fresh_with_ctx(ctx, file, &out) {
            return Ok(doc);
        }
    }
    fs::create_dir_all(&ctx.facts_dir).map_err(|e| e.to_string())?;
    let plugin = &ctx.extractor_plugin;
    let plugin_arg = format!("-fplugin={plugin}");
    let pass_arg = format!("-fpass-plugin={plugin}");
    let mut cmd = Command::new(&ctx.analysis_cc);
    cmd.arg(STD).args(ctx.include_args());
    cmd.args(LINUX_POSIX);
    cmd.args(DARWIN_FORTIFY);
    if is_header {
        cmd.args([
            "-x",
            "c",
            "-O0",
            "-fsyntax-only",
            &plugin_arg,
            "-Xclang",
            "-add-plugin",
            "-Xclang",
            "carat-facts",
            file,
        ]);
    } else {
        cmd.arg("-O0");
        cmd.args(GUARDS)
            .args(WARN_NO_WERROR)
            .arg(&plugin_arg)
            .arg(&pass_arg)
            .args(["-S", "-emit-llvm", "-o", "/dev/null", file]);
    }
    cmd.env("CARAT_FACTS_OUT", &out)
        .env("CARAT_INCLUDE", ctx.carat_include_env())
        .env("CARAT_INCLUDE_DIR", &ctx.include_dir)
        .env("CARAT_RUNTIME_DIR", &ctx.runtime_dir)
        .env("NIX_HARDENING_ENABLE", "")
        .env("NIX_CFLAGS_COMPILE", "")
        .env("NIX_LDFLAGS", "");
    let output = cmd.output().map_err(|e| format!("spawn clang: {e}"))?;
    if !Path::new(&out).exists() {
        return Err(format!(
            "extractor did not emit {out} for {file}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let text = fs::read_to_string(&out).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("parse {out}: {e}"))
}

pub fn extract_one(file: &str, is_header: bool) -> Result<FactsDoc, String> {
    let ctx = RequestCtx::from_config(CaratConfig::get());
    extract_one_with_ctx(&ctx, file, is_header)
}

pub fn load_facts_with_ctx(ctx: &RequestCtx, files: &[String]) -> Result<Vec<FactsDoc>, String> {
    files
        .par_iter()
        .map(|f| extract_one_with_ctx(ctx, f, f.ends_with(".h")))
        .collect()
}

pub fn load_facts(files: &[String]) -> Result<Vec<FactsDoc>, String> {
    let ctx = RequestCtx::from_config(CaratConfig::get());
    load_facts_with_ctx(&ctx, files)
}
