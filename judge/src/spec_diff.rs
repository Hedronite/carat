//! Stage 2: concrete differential pre-pass.
//!
//! For each mutant, compiles orig + mut into ONE native harness binary
//! (clang, -fsanitize=address,undefined -fsanitize-trap=all; traps are
//! observables), runs ~1,000 deterministic inputs (boundary values +
//! seeded PRNG), and reports the FIRST mismatching input as a gap with a
//! concrete minimal witness ({ inputs, orig, mut, trap_class }). No mismatch
//! => fall through to Stage 3 (CBMC). Trap-equivalence is first-class: a
//! mutant that traps where orig succeeds (or vice versa) is a difference,
//! never equivalent.
//!
//! Harness is native clang only; wasm32-wasi stays parity-only.
//!
//! G2 scope: arena, bytebuf (including bytebuf_join), and histo
//! (histo_bytes, histo_digest; no CARAT_GENERATOR, linked with -DCARAT_PURE
//! and src/carat_task.c). All other modules fall through to Stage 3 (CBMC).

use crate::config::{CaratConfig, RequestCtx};
use crate::facts::FactsDoc;
use crate::program::{fn_params_from_facts, Fn, Module, Program};
use crate::prove::MutantInput;

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

static DIFF_SEQ: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
enum FnKind {
    ArenaAlloc,
    ArenaAllocArray,
    ArenaReset,
    BytebufReserve,
    BytebufAppend,
    BytebufJoin,
    BytebufFree,
    BytebufView,
    HistoBytes,
    HistoDigest,
}

fn kind_of_fn(name: &str) -> Option<FnKind> {
    match name {
        "arena_alloc" => Some(FnKind::ArenaAlloc),
        "arena_alloc_array" => Some(FnKind::ArenaAllocArray),
        "arena_reset" => Some(FnKind::ArenaReset),
        "bytebuf_reserve" => Some(FnKind::BytebufReserve),
        "bytebuf_append" => Some(FnKind::BytebufAppend),
        "bytebuf_join" => Some(FnKind::BytebufJoin),
        "bytebuf_free" => Some(FnKind::BytebufFree),
        "bytebuf_view" => Some(FnKind::BytebufView),
        "histo_bytes" => Some(FnKind::HistoBytes),
        "histo_digest" => Some(FnKind::HistoDigest),
        _ => None,
    }
}

fn strip_const(s: &str) -> String {
    s.replace("const", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn owned_types(m: &Module) -> HashSet<String> {
    let mut owned = HashSet::new();
    let hdr = m.header.as_deref().unwrap_or("");
    for r in &m.facts.records {
        if r.decl_file != hdr {
            continue;
        }
        if let Some(ref n) = r.name {
            owned.insert(n.clone());
        }
        if let Some(ref tns) = r.typedef_names {
            for t in tns {
                owned.insert(t.clone());
            }
        }
    }
    owned
}

fn is_owned_type(t: &str, owned: &HashSet<String>) -> bool {
    let s = strip_const(t);
    let trimmed = s.trim();
    if owned.contains(trimmed) {
        return true;
    }
    if trimmed.ends_with('*') {
        let inner = strip_const(trimmed[..trimmed.len() - 1].trim());
        return owned.contains(inner.trim());
    }
    false
}

fn is_scalar(t: &str) -> bool {
    let s = strip_const(t);
    matches!(
        s.trim(),
        "bool"
            | "int"
            | "unsigned int"
            | "int32_t"
            | "int64_t"
            | "uint8_t"
            | "uint16_t"
            | "uint32_t"
            | "uint64_t"
            | "size_t"
            | "ptrdiff_t"
            | "long"
            | "long long"
            | "unsigned long"
            | "unsigned long long"
            | "unsigned"
            | "unsigned short"
            | "sint32_t"
            | "sint64_t"
            | "carat_instant"
            | "carat_duration"
            | "void"
            | "const uint8_t"
            | "uint8_t const"
    )
}

#[derive(Clone, Debug, PartialEq)]
struct SupportedFn {
    name: String,
    kind: FnKind,
}

fn generator_kind(m: &Module) -> &'static str {
    let gen = m
        .facts
        .claims
        .generators
        .first()
        .map(|g| g.name.as_str())
        .unwrap_or("");
    match gen {
        "arena_generate" => "arena",
        "bytebuf_generate" => "bytebuf",
        _ => "",
    }
}

fn is_u64_array_or_ptr(t_trim: &str) -> bool {
    if let Some(rest) = t_trim.strip_suffix('*') {
        let inner = strip_const(rest.trim());
        return matches!(inner.trim(), "uint64_t" | "unsigned long long");
    }
    if let Some(idx) = t_trim.find('[') {
        let inner = strip_const(t_trim[..idx].trim());
        return matches!(inner.trim(), "uint64_t" | "unsigned long long");
    }
    false
}

fn supported_fns(m: &Module, mutant_line: Option<u64>) -> Vec<SupportedFn> {
    let owned = owned_types(m);
    let gk = generator_kind(m);
    // hit fn = the function whose body_range contains the mutant line
    let hit = mutant_line.and_then(|line| {
        m.facts
            .functions
            .iter()
            .find(|fn_| {
                fn_.body_range
                    .as_ref()
                    .map(|br| br.file == m.file && br.start_line <= line && line <= br.end_line)
                    .unwrap_or(false)
            })
            .map(|fn_| fn_.name.clone())
    });

    fn reaches(fns_here: &[Fn], from: &Fn, hit: &str, seen: &mut HashSet<String>) -> bool {
        if from.name == hit {
            return true;
        }
        if !seen.insert(from.name.clone()) {
            return false;
        }
        for c in from.calls.iter().chain(from.refs.iter()) {
            if let Some(g) = fns_here.iter().find(|x| x.name == *c) {
                if reaches(fns_here, g, hit, seen) {
                    return true;
                }
            }
        }
        false
    }

    let hdr_decls: HashSet<&str> = m
        .facts
        .declarations
        .iter()
        .filter(|d| d.file == m.header.as_deref().unwrap_or(""))
        .map(|d| d.name.as_str())
        .collect();
    let pub_fns: Vec<&Fn> = m
        .fns
        .iter()
        .filter(|f| !f.internal && hdr_decls.contains(f.name.as_str()))
        .collect();
    let mut pub_fns_vec: Vec<&Fn> = Vec::new();
    match hit {
        Some(ref h) => {
            for f in &pub_fns {
                if reaches(&m.fns, f, h, &mut HashSet::new()) {
                    pub_fns_vec.push(f);
                }
            }
            pub_fns_vec.sort_by_key(|f| if f.name == *h { 0 } else { 1 });
        }
        None => {
            pub_fns_vec = pub_fns;
        }
    }

    let mut out = Vec::new();
    for f in &pub_fns_vec {
        let Some(kind) = kind_of_fn(&f.name) else {
            continue;
        };
        match kind {
            FnKind::ArenaAlloc | FnKind::ArenaAllocArray | FnKind::ArenaReset if gk != "arena" => {
                continue;
            }
            FnKind::BytebufReserve
            | FnKind::BytebufAppend
            | FnKind::BytebufJoin
            | FnKind::BytebufFree
            | FnKind::BytebufView
                if gk != "bytebuf" =>
            {
                continue;
            }
            _ => {}
        }
        let params = fn_params_from_facts(&m.facts, &f.name);
        let mut shapes = Vec::new();
        let mut ok = true;
        for (_, t) in &params {
            let base = strip_const(t);
            let t_trim = base.trim();
            if is_owned_type(t_trim, &owned) {
                shapes.push("owned".to_string());
                continue;
            }
            if is_u64_array_or_ptr(t_trim) {
                shapes.push("u64ptr".to_string());
                continue;
            }
            if t_trim.ends_with('*') {
                let inner = strip_const(t_trim[..t_trim.len() - 1].trim());
                if inner == "uint8_t" || inner == "unsigned char" || inner == "char" {
                    shapes.push("byteptr".to_string());
                    continue;
                }
                if inner == "str8" {
                    shapes.push("sliceptr".to_string());
                    continue;
                }
                ok = false;
                break;
            }
            if is_scalar(t_trim) {
                shapes.push("scalar".to_string());
                continue;
            }
            if t_trim == "str8" || t_trim == "const str8" || t_trim == "str8 const" {
                shapes.push("slice".to_string());
                continue;
            }
            ok = false;
            break;
        }
        if !ok {
            continue;
        }
        match kind {
            FnKind::ArenaAlloc => {
                if params.len() != 3
                    || shapes[0] != "owned"
                    || shapes[1] != "scalar"
                    || shapes[2] != "scalar"
                {
                    continue;
                }
            }
            FnKind::ArenaAllocArray => {
                if params.len() != 4
                    || shapes[0] != "owned"
                    || shapes[1] != "scalar"
                    || shapes[2] != "scalar"
                    || shapes[3] != "scalar"
                {
                    continue;
                }
            }
            FnKind::ArenaReset => {
                if params.len() != 1 || shapes[0] != "owned" {
                    continue;
                }
            }
            FnKind::BytebufReserve => {
                if params.len() != 2 || shapes[0] != "owned" || shapes[1] != "scalar" {
                    continue;
                }
            }
            FnKind::BytebufAppend => {
                if params.len() != 2 || shapes[0] != "owned" || shapes[1] != "slice" {
                    continue;
                }
            }
            FnKind::BytebufJoin => {
                if params.len() != 4
                    || shapes[0] != "owned"
                    || shapes[1] != "sliceptr"
                    || shapes[2] != "scalar"
                    || shapes[3] != "slice"
                {
                    continue;
                }
            }
            FnKind::BytebufFree | FnKind::BytebufView => {
                if params.len() != 1 || shapes[0] != "owned" {
                    continue;
                }
            }
            FnKind::HistoBytes => {
                if params.len() != 3
                    || shapes[0] != "byteptr"
                    || shapes[1] != "scalar"
                    || shapes[2] != "u64ptr"
                {
                    continue;
                }
            }
            FnKind::HistoDigest => {
                if params.len() != 1 || shapes[0] != "u64ptr" {
                    continue;
                }
            }
        }
        out.push(SupportedFn {
            name: f.name.clone(),
            kind,
        });
    }
    out
}

/// Emit the harness C source (shared helpers + per-fn C + dispatch + main loop).
fn resolve_abs(path: &Path, base_dir: Option<&Path>) -> std::path::PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match base_dir {
        Some(base) => base.join(path),
        None => std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join(path),
    }
}

fn harness_source(
    m: &Module,
    fns: &[SupportedFn],
    has_arena: bool,
    has_bytebuf: bool,
    has_histo: bool,
    base_dir: Option<&Path>,
) -> String {
    let mut s = String::new();
    let gen_name = m.facts.claims.generators.first().map(|g| g.name.as_str());
    // 1. rename block (same shape as spec_check's ren())
    let mut names: Vec<String> = m
        .fns
        .iter()
        .filter(|f| !f.internal)
        .map(|f| f.name.clone())
        .collect();
    if let Some(g) = gen_name {
        if !names.iter().any(|n| n == g) {
            names.push(g.to_string());
        }
    }
    names.sort_unstable();
    names.dedup();
    for n in &names {
        s.push_str(&format!("#define {} orig_{}\n", n, n));
    }
    // 2. prelude + module header (renamed via the #defines above)
    s.push_str(include_prelude().as_str());
    if let Some(ref hdr) = m.header {
        let abs = resolve_abs(Path::new(hdr), base_dir);
        s.push_str(&format!("#include \"{}\"\n", abs.display()));
    }
    // 3. extern declarations for the mut side (same __typeof__ idiom as
    //    spec_check's equivalence harness)
    for n in &names {
        if gen_name == Some(n.as_str()) {
            continue; // generator is static inline in the header; not extern
        }
        s.push_str(&format!("extern __typeof__(orig_{}) mut_{};\n", n, n));
    }
    // 4. helpers + drivers
    s.push_str(include_helpers().as_str());
    if has_arena {
        s.push_str(arena_drivers().as_str());
    }
    if has_bytebuf {
        s.push_str(bytebuf_drivers().as_str());
    }
    if has_histo {
        s.push_str(histo_drivers().as_str());
    }
    // dispatch tables + main loop
    s.push_str("static void (*serialize_inputs[])(int, char *, size_t) = {\n");
    for f in fns {
        s.push_str(&format!("  serialize_inputs_{},\n", f.name));
    }
    s.push_str("};\n");
    s.push_str("static void (*drive_fn[])(int, int, char *, size_t) = {\n");
    for f in fns {
        s.push_str(&format!("  drive_{},\n", f.name));
    }
    s.push_str("};\n\n");
    s.push_str(main_loop().as_str());
    s
}

fn include_prelude() -> String {
    r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <signal.h>
#include <setjmp.h>

#ifndef N_INPUTS
#define N_INPUTS 1000
#endif
#ifndef MAX_BYTES
#define MAX_BYTES 8
#endif
"#
    .to_string()
}

fn include_helpers() -> String {
    r#"static uint64_t g_rng;
static uint64_t rng(void) {
  g_rng ^= g_rng << 13; g_rng ^= g_rng >> 7; g_rng ^= g_rng << 17; return g_rng;
}
static const uint64_t BOUND[] = {0, 1, 2, 7, 8, 16, 63, 64, 65, 255, 256, UINT32_MAX, SIZE_MAX};
static uint64_t pick_small(int idx) {
  uint64_t v = idx < 13 ? BOUND[idx] : rng();
  return (v > 8) ? 8 : v;
}
static size_t pick_len(int idx, size_t max) {
  uint64_t v = idx < 13 ? BOUND[idx] : rng();
  if (v > max) v = max;
  return (size_t)v;
}
static uint64_t pow2(uint64_t v) {
  if (v == 0) return 1;
  v--;
  v |= v >> 1; v |= v >> 2; v |= v >> 4; v |= v >> 8; v |= v >> 16; v |= v >> 32;
  v++;
  if (v > 16) v = 16;
  return v;
}
static void fill_bytes(uint8_t *dst, size_t len) {
  for (size_t i = 0; i < len; i++) dst[i] = (uint8_t)(rng() >> 32);
}
static void set_rng(int idx) {
  g_rng = (uint64_t)((uint64_t)idx * 0x9E3779B97F4A7C15ull ^ 0x243F6A8885A308D3ull);
  if (g_rng == 0) g_rng = 0x100000001b3ull;
}
static sigjmp_buf g_buf;
static volatile sig_atomic_t g_in_call = 0;
static const char *sig_name(int sig) {
  switch (sig) {
    case SIGSEGV: return "SIGSEGV";
    case SIGBUS:  return "SIGBUS";
    case SIGFPE:  return "SIGFPE";
    case SIGILL:  return "SIGILL";
    case SIGABRT: return "SIGABRT";
    case SIGTRAP: return "SIGTRAP";
    case SIGALRM: return "SIGALRM";
    default:      return "SIGUNKNOWN";
  }
}
static void on_trap(int sig, siginfo_t *info, void *ctx) {
  (void)info; (void)ctx;
  alarm(0);
  if (!g_in_call) {
    signal(sig, SIG_DFL);
    raise(sig);
    _exit(128 + sig);
  }
  g_in_call = 0;
  siglongjmp(g_buf, sig ? sig : 1);
}
static void install_trap_handlers(void) {
  struct sigaction sa = {0};
  sa.sa_sigaction = on_trap;
  sa.sa_flags = SA_SIGINFO;
  sigemptyset(&sa.sa_mask);
  sigaction(SIGSEGV, &sa, NULL);
  sigaction(SIGBUS, &sa, NULL);
  sigaction(SIGFPE, &sa, NULL);
  sigaction(SIGILL, &sa, NULL);
  sigaction(SIGABRT, &sa, NULL);
  sigaction(SIGTRAP, &sa, NULL);
  sigaction(SIGALRM, &sa, NULL);
}
"#
    .to_string()
}

fn main_loop() -> String {
    r#"int main(void) {
  install_trap_handlers();
  for (int idx = 0; idx < N_INPUTS; idx++) {
    for (int fn_i = 0; fn_i < (int)(sizeof(serialize_inputs)/sizeof(serialize_inputs[0])); fn_i++) {
      char inbuf[1024];
      serialize_inputs[fn_i](idx, inbuf, sizeof(inbuf));
      printf("INFO %d %d %s\n", idx, fn_i, inbuf);
      fflush(stdout);
      for (int side = 0; side < 2; side++) {
        char out[8192];
        int caught_sig = sigsetjmp(g_buf, 1);
        if (caught_sig == 0) {
          g_in_call = 1;
          alarm(2);
          drive_fn[fn_i](idx, side, out, sizeof(out));
          alarm(0);
          g_in_call = 0;
          out[sizeof(out)-1] = 0;
          printf("RES %d %d %d %s\n", idx, fn_i, side, out);
          fflush(stdout);
        } else {
          alarm(0);
          g_in_call = 0;
          printf("TRAP %d %d %d %s\n", idx, fn_i, side, sig_name(caught_sig));
          fflush(stdout);
        }
      }
    }
  }
  return 0;
}
"#
    .to_string()
}

fn arena_drivers() -> String {
    r#"static void serialize_inputs_arena_alloc(int idx, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  uint64_t fn_size = pick_small(idx);
  uint64_t fn_align = pow2(pick_small(idx));
  snprintf(out, sz, "{\"gen_size\":%llu,\"gen_align\":%llu,\"fn_size\":%llu,\"fn_align\":%llu}",
           (unsigned long long)gen_size, (unsigned long long)gen_align,
           (unsigned long long)fn_size, (unsigned long long)fn_align);
  out[sz-1] = 0;
}
static void drive_arena_alloc(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  uint64_t fn_size = pick_small(idx);
  uint64_t fn_align = pow2(pick_small(idx));
  uint8_t storage[256] = {0};
  arena a;
  orig_arena_generate(&a, storage, 256u, gen_size, gen_align);
  void *p = (side == 0) ? orig_arena_alloc(&a, (size_t)fn_size, (size_t)fn_align)
                        : mut_arena_alloc(&a, (size_t)fn_size, (size_t)fn_align);
  int non_null = p != NULL;
  size_t used = (side == 0) ? orig_arena_used(&a) : mut_arena_used(&a);
  size_t cap = (side == 0) ? orig_arena_cap(&a) : mut_arena_cap(&a);
  snprintf(out, sz, "{\"ret\":%d,\"obs\":{\"used\":%zu,\"cap\":%zu}}", non_null, used, cap);
  out[sz-1] = 0;
}
static void serialize_inputs_arena_alloc_array(int idx, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  uint64_t count = pick_small(idx);
  uint64_t elem_size = pick_small(idx) + 1u;
  uint64_t align = pow2(pick_small(idx));
  snprintf(out, sz, "{\"gen_size\":%llu,\"gen_align\":%llu,\"count\":%llu,\"elem_size\":%llu,\"align\":%llu}",
           (unsigned long long)gen_size, (unsigned long long)gen_align,
           (unsigned long long)count, (unsigned long long)elem_size, (unsigned long long)align);
  out[sz-1] = 0;
}
static void drive_arena_alloc_array(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  uint64_t count = pick_small(idx);
  uint64_t elem_size = pick_small(idx) + 1u;
  uint64_t align = pow2(pick_small(idx));
  uint8_t storage[256] = {0};
  arena a;
  orig_arena_generate(&a, storage, 256u, gen_size, gen_align);
  void *p = (side == 0) ? orig_arena_alloc_array(&a, (size_t)count, (size_t)elem_size, (size_t)align)
                        : mut_arena_alloc_array(&a, (size_t)count, (size_t)elem_size, (size_t)align);
  int non_null = p != NULL;
  size_t used = (side == 0) ? orig_arena_used(&a) : mut_arena_used(&a);
  size_t cap = (side == 0) ? orig_arena_cap(&a) : mut_arena_cap(&a);
  snprintf(out, sz, "{\"ret\":%d,\"obs\":{\"used\":%zu,\"cap\":%zu}}", non_null, used, cap);
  out[sz-1] = 0;
}
static void serialize_inputs_arena_reset(int idx, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  snprintf(out, sz, "{\"gen_size\":%llu,\"gen_align\":%llu}", (unsigned long long)gen_size, (unsigned long long)gen_align);
  out[sz-1] = 0;
}
static void drive_arena_reset(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  uint64_t gen_size = pick_small(idx);
  uint64_t gen_align = pow2(pick_small(idx));
  uint8_t storage[256] = {0};
  arena a;
  orig_arena_generate(&a, storage, 256u, gen_size, gen_align);
  (side == 0) ? (void)orig_arena_reset(&a) : (void)mut_arena_reset(&a);
  size_t used = (side == 0) ? orig_arena_used(&a) : mut_arena_used(&a);
  size_t cap = (side == 0) ? orig_arena_cap(&a) : mut_arena_cap(&a);
  snprintf(out, sz, "{\"ret\":\"void\",\"obs\":{\"used\":%zu,\"cap\":%zu}}", used, cap);
  out[sz-1] = 0;
}
"#
    .to_string()
}

fn bytebuf_drivers() -> String {
    r#"static void serialize_inputs_bytebuf_reserve(int idx, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t bytes[8] = {0};
  fill_bytes(bytes, gen_len);
  uint64_t additional = pick_small(idx);
  char buf[640];
  int len = (int)snprintf(buf, sizeof(buf), "{\"gen_len\":%zu,\"gen_bytes\":[", gen_len);
  for (size_t i = 0; i < gen_len; i++)
    len += (int)snprintf(buf + len, sizeof(buf) - (size_t)len, "%s%u", i == 0 ? "" : ",", (unsigned)bytes[i]);
  snprintf(buf + len, sizeof(buf) - (size_t)len, "],\"additional\":%llu}", (unsigned long long)additional);
  snprintf(out, sz, "%s", buf);
  out[sz-1] = 0;
}
static void drive_bytebuf_reserve(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t bytes[8] = {0};
  fill_bytes(bytes, gen_len);
  uint64_t additional = pick_small(idx);
  bytebuf b;
  orig_bytebuf_generate(&b, bytes, gen_len);
  bytebuf_error e = (side == 0) ? orig_bytebuf_reserve(&b, (size_t)additional)
                                : mut_bytebuf_reserve(&b, (size_t)additional);
  str8 v = (side == 0) ? orig_bytebuf_view(&b) : mut_bytebuf_view(&b);
  snprintf(out, sz, "{\"ret\":%d,\"obs\":{\"view_len\":%zu}}", (int)e, v.len);
  orig_bytebuf_free(&b);
  out[sz-1] = 0;
}
static void serialize_inputs_bytebuf_append(int idx, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t gen_bytes[8] = {0};
  fill_bytes(gen_bytes, gen_len);
  size_t s_len = pick_len(idx, 8);
  uint8_t s_bytes[8] = {0};
  fill_bytes(s_bytes, s_len);
  char buf[640];
  int len = (int)snprintf(buf, sizeof(buf), "{\"gen_len\":%zu,\"gen_bytes\":[", gen_len);
  for (size_t i = 0; i < gen_len; i++)
    len += (int)snprintf(buf + len, sizeof(buf) - (size_t)len, "%s%u", i == 0 ? "" : ",", (unsigned)gen_bytes[i]);
  len += (int)snprintf(buf + len, sizeof(buf) - (size_t)len, "],\"s_len\":%zu,\"s_bytes\":[", s_len);
  for (size_t i = 0; i < s_len; i++)
    len += (int)snprintf(buf + len, sizeof(buf) - (size_t)len, "%s%u", i == 0 ? "" : ",", (unsigned)s_bytes[i]);
  snprintf(buf + len, sizeof(buf) - (size_t)len, "]}");
  snprintf(out, sz, "%s", buf);
  out[sz-1] = 0;
}
static void drive_bytebuf_append(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t gen_bytes[8] = {0};
  fill_bytes(gen_bytes, gen_len);
  size_t s_len = pick_len(idx, 8);
  uint8_t s_bytes[8] = {0};
  fill_bytes(s_bytes, s_len);
  bytebuf b;
  orig_bytebuf_generate(&b, gen_bytes, gen_len);
  str8 s = {.data = s_bytes, .len = s_len};
  bytebuf_error e = (side == 0) ? orig_bytebuf_append(&b, s) : mut_bytebuf_append(&b, s);
  str8 v = (side == 0) ? orig_bytebuf_view(&b) : mut_bytebuf_view(&b);
  snprintf(out, sz, "{\"ret\":%d,\"obs\":{\"view_len\":%zu}}", (int)e, v.len);
  orig_bytebuf_free(&b);
  out[sz-1] = 0;
}
typedef struct {
  size_t gen_len;
  uint8_t gen_bytes[8];
  size_t n;
  size_t part_len[4];
  uint8_t part_bytes[4][8];
  size_t sep_len;
  uint8_t sep_bytes[8];
} join_case;
static void gen_bytebuf_join(int idx, join_case *c) {
  memset(c, 0, sizeof(*c));
  set_rng(idx);
  if (idx < 5) {
    /* Explicit n = 0, 1, 2, 3, 4 with non-empty parts and sep. */
    c->gen_len = (idx % 2 == 0) ? 0 : 2;
    fill_bytes(c->gen_bytes, c->gen_len);
    c->n = (size_t)idx;
    c->sep_len = 1;
    c->sep_bytes[0] = (uint8_t)',';
    for (size_t i = 0; i < c->n; i++) {
      c->part_len[i] = (i % 2) + 1;
      fill_bytes(c->part_bytes[i], c->part_len[i]);
    }
  } else if (idx == 5) {
    c->gen_len = 3; fill_bytes(c->gen_bytes, c->gen_len);
    c->n = 2; c->sep_len = 0;
    c->part_len[0] = 2; fill_bytes(c->part_bytes[0], 2);
    c->part_len[1] = 3; fill_bytes(c->part_bytes[1], 3);
  } else if (idx == 6) {
    c->gen_len = 0;
    c->n = 3; c->sep_len = 2; fill_bytes(c->sep_bytes, 2);
    c->part_len[0] = 0;
    c->part_len[1] = 2; fill_bytes(c->part_bytes[1], 2);
    c->part_len[2] = 0;
  } else if (idx == 7) {
    c->gen_len = 4; fill_bytes(c->gen_bytes, 4);
    c->n = 4; c->sep_len = 0;
    for (size_t i = 0; i < 4; i++) { c->part_len[i] = 0; }
  } else if (idx == 8) {
    c->gen_len = 0;
    c->n = 1; c->sep_len = 3; fill_bytes(c->sep_bytes, 3);
    c->part_len[0] = 0;
  } else {
    c->gen_len = (rng() % 3 == 0) ? 0 : (size_t)(rng() % 9);
    fill_bytes(c->gen_bytes, c->gen_len);
    c->n = (size_t)(rng() % 5);
    c->sep_len = (rng() % 4 == 0) ? 0 : (size_t)(rng() % 9);
    fill_bytes(c->sep_bytes, c->sep_len);
    for (size_t i = 0; i < c->n; i++) {
      c->part_len[i] = (rng() % 4 == 0) ? 0 : (size_t)(rng() % 9);
      fill_bytes(c->part_bytes[i], c->part_len[i]);
    }
  }
}
static void serialize_inputs_bytebuf_join(int idx, char *out, size_t sz) {
  join_case c;
  gen_bytebuf_join(idx, &c);
  size_t pos = 0;
  int w = snprintf(out + pos, sz - pos, "{\"gen_len\":%zu,\"n\":%zu,\"sep_len\":%zu,\"sep\":[",
                   c.gen_len, c.n, c.sep_len);
  if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  for (size_t i = 0; i < c.sep_len && pos + 8 < sz; i++) {
    w = snprintf(out + pos, sz - pos, "%s%u", i == 0 ? "" : ",", (unsigned)c.sep_bytes[i]);
    if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  }
  w = snprintf(out + pos, sz - pos, "],\"parts\":[");
  if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  for (size_t i = 0; i < c.n && pos + 16 < sz; i++) {
    w = snprintf(out + pos, sz - pos, "%s[", i == 0 ? "" : ",");
    if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
    for (size_t j = 0; j < c.part_len[i] && pos + 8 < sz; j++) {
      w = snprintf(out + pos, sz - pos, "%s%u", j == 0 ? "" : ",", (unsigned)c.part_bytes[i][j]);
      if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
    }
    w = snprintf(out + pos, sz - pos, "]");
    if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  }
  if (pos + 3 < sz) snprintf(out + pos, sz - pos, "]}");
  out[sz-1] = 0;
}
static void drive_bytebuf_join(int idx, int side, char *out, size_t sz) {
  join_case c;
  gen_bytebuf_join(idx, &c);
  uint8_t *sep_buf = c.sep_len ? (uint8_t *)malloc(c.sep_len) : NULL;
  if (sep_buf) memcpy(sep_buf, c.sep_bytes, c.sep_len);
  str8 sep = {.data = sep_buf, .len = c.sep_len};
  str8 *parts = c.n ? (str8 *)calloc(c.n, sizeof(str8)) : NULL;
  for (size_t i = 0; i < c.n; i++) {
    uint8_t *pb = c.part_len[i] ? (uint8_t *)malloc(c.part_len[i]) : NULL;
    if (pb) memcpy(pb, c.part_bytes[i], c.part_len[i]);
    parts[i] = (str8){.data = pb, .len = c.part_len[i]};
  }
  bytebuf b;
  orig_bytebuf_generate(&b, c.gen_bytes, c.gen_len);
  bytebuf_error e = (side == 0) ? orig_bytebuf_join(&b, parts, c.n, sep)
                                : mut_bytebuf_join(&b, parts, c.n, sep);
  str8 v = (side == 0) ? orig_bytebuf_view(&b) : mut_bytebuf_view(&b);
  size_t pos = 0;
  int w = snprintf(out + pos, sz - pos, "{\"ret\":%d,\"obs\":{\"view_len\":%zu,\"data\":[", (int)e, v.len);
  if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  size_t nd = v.len < 64 ? v.len : 64;
  if (v.data != NULL) {
    for (size_t i = 0; i < nd && pos + 8 < sz; i++) {
      w = snprintf(out + pos, sz - pos, "%s%u", i == 0 ? "" : ",", (unsigned)v.data[i]);
      if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
    }
  }
  if (pos + 4 < sz) snprintf(out + pos, sz - pos, "]}}");
  out[sz-1] = 0;
  orig_bytebuf_free(&b);
  for (size_t i = 0; i < c.n; i++) free((void *)parts[i].data);
  free(parts);
  free(sep_buf);
}
static void serialize_inputs_bytebuf_free(int idx, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t gen_bytes[8] = {0};
  fill_bytes(gen_bytes, gen_len);
  char buf[512];
  int len = (int)snprintf(buf, sizeof(buf), "{\"gen_len\":%zu,\"gen_bytes\":[", gen_len);
  for (size_t i = 0; i < gen_len; i++)
    len += (int)snprintf(buf + len, sizeof(buf) - (size_t)len, "%s%u", i == 0 ? "" : ",", (unsigned)gen_bytes[i]);
  snprintf(buf + len, sizeof(buf) - (size_t)len, "]}");
  snprintf(out, sz, "%s", buf);
  out[sz-1] = 0;
}
static void drive_bytebuf_free(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t gen_bytes[8] = {0};
  fill_bytes(gen_bytes, gen_len);
  bytebuf b;
  orig_bytebuf_generate(&b, gen_bytes, gen_len);
  (side == 0) ? (void)orig_bytebuf_free(&b) : (void)mut_bytebuf_free(&b);
  snprintf(out, sz, "{\"ret\":\"void\"}");
  out[sz-1] = 0;
}
static void serialize_inputs_bytebuf_view(int idx, char *out, size_t sz) {
  serialize_inputs_bytebuf_free(idx, out, sz);
}
static void drive_bytebuf_view(int idx, int side, char *out, size_t sz) {
  set_rng(idx);
  size_t gen_len = pick_len(idx, 8);
  uint8_t gen_bytes[8] = {0};
  fill_bytes(gen_bytes, gen_len);
  bytebuf b;
  orig_bytebuf_generate(&b, gen_bytes, gen_len);
  str8 v = (side == 0) ? orig_bytebuf_view(&b) : mut_bytebuf_view(&b);
  char data_json[128];
  size_t d = 0;
  snprintf(data_json + d, sizeof(data_json) - d, "[");
  d = strlen(data_json);
  size_t nd = v.len < 8 ? v.len : 8;
  for (size_t i = 0; i < nd; i++) {
    snprintf(data_json + d, sizeof(data_json) - d, "%s%u", i == 0 ? "" : ",", (unsigned)v.data[i]);
    d = strlen(data_json);
  }
  snprintf(data_json + d, sizeof(data_json) - d, "]");
  snprintf(out, sz, "{\"ret\":\"void\",\"obs\":{\"view_len\":%zu,\"data\":%s}}", v.len, data_json);
  orig_bytebuf_free(&b);
  out[sz-1] = 0;
}
"#
    .to_string()
}

fn histo_drivers() -> String {
    r#"static const size_t HISTO_LENS[] = {0, 1, 2, 7, 8, 9, 15, 16, 17, 63, 64, 65, 255, 256, 300};
static uint64_t fnv1a_buckets(const uint64_t *h, size_t count) {
  uint64_t d = UINT64_C(14695981039346656037);
  for (size_t b = 0; b < count; b++) {
    uint64_t v = h[b];
    for (int i = 0; i < 8; i++) {
      d ^= (v >> (8 * i)) & 0xFFu;
      d *= UINT64_C(1099511628211);
    }
  }
  return d;
}
static void gen_histo_bytes(int idx, size_t *n_out, uint8_t *data_out) {
  set_rng(idx);
  size_t n = (idx < 15) ? HISTO_LENS[idx] : (size_t)(rng() % 301);
  *n_out = n;
  fill_bytes(data_out, n);
}
static void serialize_inputs_histo_bytes(int idx, char *out, size_t sz) {
  size_t n = 0;
  uint8_t data[300] = {0};
  gen_histo_bytes(idx, &n, data);
  size_t pos = 0;
  int w = snprintf(out + pos, sz - pos, "{\"n\":%zu,\"sample\":[", n);
  if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  size_t ns = n < 16 ? n : 16;
  for (size_t i = 0; i < ns && pos + 8 < sz; i++) {
    w = snprintf(out + pos, sz - pos, "%s%u", i == 0 ? "" : ",", (unsigned)data[i]);
    if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  }
  if (pos + 3 < sz) snprintf(out + pos, sz - pos, "]}");
  out[sz-1] = 0;
}
static void drive_histo_bytes(int idx, int side, char *out, size_t sz) {
  size_t n = 0;
  uint8_t raw[300] = {0};
  gen_histo_bytes(idx, &n, raw);
  uint8_t *data = n ? (uint8_t *)malloc(n) : NULL;
  if (data) memcpy(data, raw, n);
  uint64_t *buckets = (uint64_t *)calloc(256, sizeof(uint64_t));
  if (side == 0) orig_histo_bytes(data, n, buckets);
  else mut_histo_bytes(data, n, buckets);
  uint64_t digest = fnv1a_buckets(buckets, 256);
  uint64_t total = 0;
  size_t nz = 0;
  for (size_t b = 0; b < 256; b++) {
    total += buckets[b];
    if (buckets[b] != 0) nz++;
  }
  size_t pos = 0;
  int w = snprintf(out + pos, sz - pos, "{\"digest\":\"%016llx\",\"total\":%llu,\"nz\":%zu,\"buckets\":[",
                   (unsigned long long)digest, (unsigned long long)total, nz);
  if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  for (size_t b = 0; b < 256 && pos + 24 < sz; b++) {
    w = snprintf(out + pos, sz - pos, "%s%llu", b == 0 ? "" : ",", (unsigned long long)buckets[b]);
    if (w > 0 && (size_t)w < sz - pos) pos += (size_t)w;
  }
  if (pos + 3 < sz) snprintf(out + pos, sz - pos, "]}");
  out[sz-1] = 0;
  free(buckets);
  free(data);
}
static const char *gen_histo_digest(int idx, uint64_t *h) {
  memset(h, 0, 256 * sizeof(uint64_t));
  set_rng(idx);
  switch (idx) {
    case 0: return "zeros";
    case 1: h[255] = UINT64_C(1) << 56; return "last_high_byte";
    case 2: h[0] = UINT64_MAX; return "first_max";
    case 3: h[255] = UINT64_MAX; return "last_max";
    case 4: for (size_t b = 0; b < 256; b++) h[b] = UINT64_MAX; return "all_max";
    case 5: for (size_t b = 0; b < 256; b++) h[b] = 1; return "all_one";
    case 6: for (size_t b = 0; b < 256; b++) h[b] = UINT64_C(1) << (b % 64); return "bit_walk";
    case 7: for (size_t b = 0; b < 256; b++) h[b] = (uint64_t)b; return "ramp";
    case 8: for (size_t b = 0; b < 256; b++) h[b] = UINT64_MAX - (uint64_t)b; return "rev_max";
    default: for (size_t b = 0; b < 256; b++) h[b] = rng(); return "prng";
  }
}
static void serialize_inputs_histo_digest(int idx, char *out, size_t sz) {
  uint64_t h[256];
  const char *kind = gen_histo_digest(idx, h);
  snprintf(out, sz, "{\"kind\":\"%s\",\"idx\":%d,\"h0\":%llu,\"h255\":%llu}",
           kind, idx, (unsigned long long)h[0], (unsigned long long)h[255]);
  out[sz-1] = 0;
}
static void drive_histo_digest(int idx, int side, char *out, size_t sz) {
  uint64_t *h = (uint64_t *)calloc(256, sizeof(uint64_t));
  gen_histo_digest(idx, h);
  uint64_t d = (side == 0) ? orig_histo_digest(h) : mut_histo_digest(h);
  snprintf(out, sz, "{\"ret\":\"%016llx\"}", (unsigned long long)d);
  out[sz-1] = 0;
  free(h);
}
"#
    .to_string()
}

/// Write the orig.c/mut.c renamed sources next to the harness.
fn write_orig_mut(
    m: &Module,
    orig_file: &Path,
    cand_file: &Path,
    dir: &Path,
    base_dir: Option<&Path>,
) -> Result<(), String> {
    let mut names: Vec<&str> = m
        .fns
        .iter()
        .filter(|f| !f.internal)
        .map(|f| f.name.as_str())
        .collect();
    // The generator is a static inline in the header (internal linkage);
    // rename it too so orig/mut each get their own copy in the same TU.
    if let Some(g) = m.facts.claims.generators.first() {
        if !names.contains(&g.name.as_str()) {
            names.push(g.name.as_str());
        }
    }
    names.sort_unstable();
    names.dedup();
    let ren = |pre: &str| -> String {
        names
            .iter()
            .map(|n| format!("#define {n} {pre}_{n}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let orig_c = dir.join("orig.c");
    let mut_c = dir.join("mut.c");
    let orig_abs = resolve_abs(orig_file, base_dir);
    let cand_abs = resolve_abs(cand_file, base_dir);
    fs::write(
        &orig_c,
        format!("{}\n#include \"{}\"\n", ren("orig"), orig_abs.display()),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &mut_c,
        format!("{}\n#include \"{}\"\n", ren("mut"), cand_abs.display()),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn all_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(oa), Value::Object(ob)) => {
            if oa.len() != ob.len() {
                return false;
            }
            for (k, v) in oa {
                let Some(wb) = ob.get(k) else {
                    return false;
                };
                if !all_eq(v, wb) {
                    return false;
                }
            }
            true
        }
        (Value::Array(aa), Value::Array(ba)) => {
            aa.len() == ba.len() && aa.iter().zip(ba.iter()).all(|(x, y)| all_eq(x, y))
        }
        _ => a == b,
    }
}

/// Parse harness stdout lines (INFO/RES/TRAP) and return `Some((fn_name, witness))`
/// on the first mismatch or trap asymmetry.
fn parse_harness_lines<I, S>(lines: I, fn_names: &[&str]) -> Option<(String, Value)>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut current: Option<(String, Value, [Option<Value>; 2])> = None;
    for raw in lines {
        let line = raw.as_ref();
        let rest: Vec<&str> = line.splitn(4, ' ').collect();
        let Some(tag) = rest.first() else { continue };
        match *tag {
            "INFO" => {
                let fn_i: usize = rest.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                let fn_name = fn_names.get(fn_i).copied().unwrap_or("unknown").to_string();
                let json_str = rest.get(3).unwrap_or(&"{}");
                let inputs: Value = serde_json::from_str(json_str).unwrap_or(json!({}));
                current = Some((fn_name, inputs, [None, None]));
            }
            "RES" | "TRAP" => {
                let Some(payload_rest) = rest.get(3) else {
                    continue;
                };
                let mut rs = payload_rest.splitn(2, ' ');
                let sid: usize = rs.next().unwrap_or("").parse().unwrap_or(99);
                if sid >= 2 {
                    continue;
                }
                let payload = rs.next().unwrap_or("");
                let Some((ref fn_name, ref inputs, ref mut sides)) = current else {
                    continue;
                };
                if *tag == "TRAP" {
                    let class = payload.trim().to_string();
                    sides[sid] = Some(json!({"trap": class, "out": Value::Null}));
                } else {
                    let out_json: Value = serde_json::from_str(payload).unwrap_or(json!({}));
                    sides[sid] = Some(out_json);
                }
                if sides.iter().all(|s| s.is_some()) {
                    let orig_s = sides[0].clone().unwrap();
                    let mut_s = sides[1].clone().unwrap();
                    let orig_trap = orig_s
                        .get("trap")
                        .and_then(|v| v.as_str())
                        .unwrap_or("none")
                        .to_string();
                    let mut_trap = mut_s
                        .get("trap")
                        .and_then(|v| v.as_str())
                        .unwrap_or("none")
                        .to_string();
                    let orig_out = if orig_s.get("trap").is_some() {
                        Value::Null
                    } else {
                        orig_s
                    };
                    let mut_out = if mut_s.get("trap").is_some() {
                        Value::Null
                    } else {
                        mut_s
                    };
                    let one_trap = (orig_trap != "none") != (mut_trap != "none");
                    let both_trap = orig_trap != "none" && mut_trap != "none";
                    let eq = all_eq(&orig_out, &mut_out);
                    if one_trap || (!both_trap && !eq) {
                        let trap_class = if orig_trap != "none" {
                            orig_trap.clone()
                        } else {
                            mut_trap.clone()
                        };
                        let witness = json!({
                            "inputs": inputs.clone(),
                            "orig": { "out": orig_out, "trap": orig_trap },
                            "mut": { "out": mut_out, "trap": mut_trap },
                            "trap_class": trap_class,
                        });
                        return Some((fn_name.clone(), witness));
                    }
                    current = None;
                }
            }
            _ => {}
        }
    }
    None
}

const HARNESS_ASAN_OPTIONS: &str = "detect_leaks=0";

fn harness_compile_args(
    ctx: &RequestCtx,
    dir: &Path,
    uses_tasks: bool,
    extra_include_dirs: &[std::path::PathBuf],
) -> Vec<String> {
    let mut args = vec![
        "-std=c23".to_string(),
        "-D_POSIX_C_SOURCE=200809L".to_string(),
        "-O2".to_string(),
        "-g".to_string(),
        "-fsanitize=address,undefined".to_string(),
        "-fsanitize-trap=all".to_string(),
    ];
    for inc in &ctx.include_dirs {
        args.push("-I".to_string());
        args.push(inc.clone());
    }
    for inc in extra_include_dirs {
        let s = inc.to_string_lossy().into_owned();
        if !ctx.include_dirs.iter().any(|d| d == &s) {
            args.push("-I".to_string());
            args.push(s);
        }
    }
    args.push("-I".to_string());
    args.push(dir.to_string_lossy().into_owned());
    if uses_tasks {
        args.push("-DCARAT_PURE".to_string());
    }
    if let Some(n) = ctx.small_cap {
        args.push(format!("-DCARAT_SPEC_SMALL_CAP={n}"));
    }
    args
}

fn run_harness_bin(
    harness_bin: &Path,
    fn_names: &[&str],
    secs: &dyn std::ops::Fn() -> f64,
    obj: &serde_json::Map<String, Value>,
) -> Value {
    let mut child = match Command::new(harness_bin.to_string_lossy().as_ref())
        .env("ASAN_OPTIONS", HARNESS_ASAN_OPTIONS)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let mut o = obj.clone();
            o.insert("verdict".into(), Value::String("unknown".into()));
            o.insert("why".into(), Value::String(format!("spawn: {e}")));
            o.insert("seconds".into(), json!(secs()));
            return Value::Object(o);
        }
    };
    let stdout = child.stdout.take().unwrap();
    use std::io::{BufRead, BufReader};
    let lines = BufReader::new(stdout).lines().map_while(Result::ok);
    let result = parse_harness_lines(lines, fn_names);

    let mut o = obj.clone();
    match result {
        Some((fn_name, w)) => {
            let _ = child.kill();
            let _ = child.wait();
            o.insert("verdict".into(), Value::String("gap".into()));
            o.insert("fn".into(), Value::String(fn_name));
            o.insert("witness".into(), w);
            o.insert("seconds".into(), json!(secs()));
        }
        None => {
            // F3: never treat an abnormal exit / signal kill as "clear".
            match child.wait() {
                Ok(status) if status.success() => {
                    o.insert("verdict".into(), Value::String("clear".into()));
                    o.insert("seconds".into(), json!(secs()));
                }
                Ok(status) => {
                    o.insert("verdict".into(), Value::String("unknown".into()));
                    o.insert(
                        "why".into(),
                        Value::String(format!("harness exited abnormally: {status}")),
                    );
                    o.insert("seconds".into(), json!(secs()));
                }
                Err(e) => {
                    o.insert("verdict".into(), Value::String("unknown".into()));
                    o.insert("why".into(), Value::String(format!("harness wait: {e}")));
                    o.insert("seconds".into(), json!(secs()));
                }
            }
        }
    }
    Value::Object(o)
}

fn stage2_diff_internal(
    m: &Module,
    orig_file: &Path,
    cand_file: &Path,
    mutant_line: Option<u64>,
    ctx: &RequestCtx,
    base_dir: Option<&Path>,
    obj: serde_json::Map<String, Value>,
    t0: Instant,
) -> Value {
    let secs = || (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    let fns = supported_fns(m, mutant_line);
    if fns.is_empty() {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert(
            "why".into(),
            Value::String("no supported public fns reachable".into()),
        );
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    }

    let parent_name = cand_file
        .parent()
        .and_then(|x| x.file_name())
        .and_then(|x| x.to_str())
        .unwrap_or("cand");
    let seq = DIFF_SEQ.fetch_add(1, Ordering::Relaxed);
    let label = mutant_line
        .map(|l| format!("diff_{parent_name}_{l}_{seq}"))
        .unwrap_or_else(|| format!("diff_files_{seq}"));
    let dir = ctx.spec_dir.join(&m.name).join(label);
    if let Err(e) = fs::create_dir_all(&dir) {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert("why".into(), Value::String(format!("mkdir: {e}")));
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    }
    if let Err(e) = write_orig_mut(m, orig_file, cand_file, &dir, base_dir) {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert("why".into(), Value::String(format!("write orig/mut: {e}")));
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    }

    let has_arena = fns.iter().any(|f| {
        matches!(
            f.kind,
            FnKind::ArenaAlloc | FnKind::ArenaAllocArray | FnKind::ArenaReset
        )
    });
    let has_bytebuf = fns.iter().any(|f| {
        matches!(
            f.kind,
            FnKind::BytebufReserve
                | FnKind::BytebufAppend
                | FnKind::BytebufJoin
                | FnKind::BytebufFree
                | FnKind::BytebufView
        )
    });
    let has_histo = fns
        .iter()
        .any(|f| matches!(f.kind, FnKind::HistoBytes | FnKind::HistoDigest));

    let harness_c = dir.join("harness.c");
    let harness_bin = dir.join("harness_bin");
    let src = harness_source(m, &fns, has_arena, has_bytebuf, has_histo, base_dir);
    if let Err(e) = fs::write(&harness_c, &src) {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert("why".into(), Value::String(format!("write harness: {e}")));
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    }

    let mut extra_incs = Vec::new();
    if let Some(ref hdr) = m.header {
        let abs_hdr = resolve_abs(Path::new(hdr), base_dir);
        if let Some(parent) = abs_hdr.parent() {
            extra_incs.push(parent.to_path_buf());
        }
    }
    let uses_tasks = m
        .facts
        .preprocessor
        .includes
        .iter()
        .any(|i| i.target == "carat_task.h");
    let mut cmd = Command::new(&ctx.analysis_cc);
    cmd.args(harness_compile_args(ctx, &dir, uses_tasks, &extra_incs));
    let orig_c = dir.join("orig.c");
    let mut_c = dir.join("mut.c");
    cmd.arg(&harness_c).arg(&orig_c).arg(&mut_c);
    if uses_tasks {
        cmd.arg(ctx.runtime_task_c());
    }
    cmd.arg("-o").arg(&harness_bin);
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            let mut o = obj;
            o.insert("verdict".into(), Value::String("unknown".into()));
            o.insert("why".into(), Value::String(format!("compile spawn: {e}")));
            o.insert("seconds".into(), json!(secs()));
            return Value::Object(o);
        }
    };
    if !out.status.success() {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert(
            "why".into(),
            Value::String(format!(
                "compile failed: {}",
                String::from_utf8_lossy(&out.stderr)
                    .chars()
                    .take(800)
                    .collect::<String>()
            )),
        );
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    }

    let fn_names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
    run_harness_bin(&harness_bin, &fn_names, &secs, &obj)
}

/// Run the stage 2 harness for ONE mutant. Returns a JSON verdict object:
/// verdict="gap" with fn + witness, "clear", or "unknown".
pub fn stage2_check(p: &Program, _all_facts: &[FactsDoc], mutant: &MutantInput) -> Value {
    let t0 = Instant::now();
    let secs = || (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    let mut obj = serde_json::to_value(mutant).unwrap();
    let obj = obj.as_object_mut().unwrap().clone();
    let Some(m) = p.modules.iter().find(|x| x.name == mutant.module) else {
        let mut o = obj;
        o.insert("verdict".into(), Value::String("unknown".into()));
        o.insert("seconds".into(), json!(secs()));
        return Value::Object(o);
    };
    let ctx = RequestCtx::from_config(CaratConfig::get());
    stage2_diff_internal(
        m,
        Path::new(&m.file),
        Path::new(&mutant.file),
        Some(mutant.line),
        &ctx,
        None,
        obj,
        t0,
    )
}

/// Run the Stage 2 concrete differential harness directly comparing
/// `reference_c` against `candidate_c` across ALL supported public functions
/// of `reference_m` (no single-line mutant filter, no CBMC, no `OnceLock`).
pub fn stage2_diff_files(
    reference_m: &Module,
    reference_c: &Path,
    candidate_c: &Path,
    ctx: &RequestCtx,
) -> Value {
    let t0 = Instant::now();
    let mut obj = serde_json::Map::new();
    obj.insert("module".into(), Value::String(reference_m.name.clone()));
    stage2_diff_internal(
        reference_m,
        reference_c,
        candidate_c,
        None,
        ctx,
        Some(&ctx.datum_root),
        obj,
        t0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_of_fn_includes_bytebuf_join_and_histo() {
        assert_eq!(kind_of_fn("bytebuf_join"), Some(FnKind::BytebufJoin));
        assert_eq!(kind_of_fn("histo_bytes"), Some(FnKind::HistoBytes));
        assert_eq!(kind_of_fn("histo_digest"), Some(FnKind::HistoDigest));
        assert!(is_u64_array_or_ptr("uint64_t *"));
        assert!(is_u64_array_or_ptr("const uint64_t *"));
        assert!(is_u64_array_or_ptr("uint64_t[256]"));
        assert!(!is_u64_array_or_ptr("uint8_t *"));
    }

    #[test]
    fn harness_helpers_use_sigsetjmp_sigtrap_and_g_in_call() {
        let helpers = include_helpers();
        let main = main_loop();
        assert!(helpers.contains("sig_atomic_t g_in_call = 0"));
        assert!(helpers.contains("if (!g_in_call)"));
        assert!(helpers.contains("sigaction(SIGTRAP, &sa, NULL);"));
        assert!(helpers.contains("siglongjmp(g_buf, sig ? sig : 1);"));
        assert!(helpers.contains("\"SIGTRAP\""));
        assert!(!helpers.contains("trap_line"));
        assert!(main.contains("sigsetjmp(g_buf, 1)"));
        assert!(!main.contains("setjmp(g_buf)"));
        assert!(main.contains("g_in_call = 1;"));
        assert!(main.contains("g_in_call = 0;"));
        assert!(main.contains("sig_name(caught_sig)"));
    }

    #[test]
    fn bytebuf_and_histo_drivers_cover_boundaries_and_free() {
        let bb = bytebuf_drivers();
        assert!(bb.contains("drive_bytebuf_join"));
        assert!(bb.contains("serialize_inputs_bytebuf_join"));
        assert!(bb.contains("orig_bytebuf_free(&b);"));
        let histo = histo_drivers();
        assert!(histo.contains("0, 1, 2, 7, 8, 9, 15, 16, 17, 63, 64, 65, 255, 256, 300"));
        assert!(histo.contains("UINT64_C(1) << 56"));
        assert!(histo.contains("UINT64_MAX"));
        assert!(histo.contains("drive_histo_bytes"));
        assert!(histo.contains("drive_histo_digest"));
    }

    #[test]
    fn parse_harness_captures_sigtrap_and_fn_name() {
        let lines = vec![
            r#"INFO 0 1 {"n":8,"sample":[1,2,3]}"#,
            r#"RES 0 1 0 {"digest":"deadbeef00000000","total":8,"nz":2,"buckets":[]}"#,
            r#"TRAP 0 1 1 SIGTRAP"#,
        ];
        let (fn_name, witness) = parse_harness_lines(lines, &["histo_digest", "histo_bytes"]).unwrap();
        assert_eq!(fn_name, "histo_bytes");
        assert_eq!(witness.get("trap_class").and_then(|v| v.as_str()), Some("SIGTRAP"));
        assert_eq!(witness["mut"]["trap"].as_str(), Some("SIGTRAP"));
        assert_eq!(witness["orig"]["trap"].as_str(), Some("none"));
    }

    #[test]
    fn parse_harness_detects_value_mismatch_with_fn_name() {
        let lines = vec![
            r#"INFO 0 0 {"kind":"last_high_byte","idx":1}"#,
            r#"RES 0 0 0 {"ret":"aaaaaaaaaaaaaaaa"}"#,
            r#"RES 0 0 1 {"ret":"bbbbbbbbbbbbbbbb"}"#,
        ];
        let (fn_name, witness) = parse_harness_lines(lines, &["histo_digest"]).unwrap();
        assert_eq!(fn_name, "histo_digest");
        assert_eq!(witness.get("trap_class").and_then(|v| v.as_str()), Some("none"));
        assert_eq!(witness["orig"]["out"]["ret"].as_str(), Some("aaaaaaaaaaaaaaaa"));
        assert_eq!(witness["mut"]["out"]["ret"].as_str(), Some("bbbbbbbbbbbbbbbb"));
    }

    #[test]
    fn harness_compile_args_includes_posix_and_ctx_dirs() {
        let ctx = RequestCtx {
            work_dir: std::path::PathBuf::from("/tmp/w"),
            facts_dir: std::path::PathBuf::from("/tmp/w/facts"),
            spec_dir: std::path::PathBuf::from("/tmp/w/spec"),
            include_dirs: vec!["/rt/include".to_string(), "/hdr".to_string()],
            include_dir: "/rt/include".to_string(),
            runtime_dir: "/rt/src".to_string(),
            ledger_path: std::path::PathBuf::from("/tmp/w/ledger.json"),
            small_cap: Some(4),
            no_facts_cache: true,
            analysis_cc: "clang".to_string(),
            extractor_plugin: "plugin.so".to_string(),
            cbmc: "cbmc".to_string(),
            zig: "zig".to_string(),
            wasmtime: "wasmtime".to_string(),
            datum_root: std::path::PathBuf::from("/root"),
        };
        let args = harness_compile_args(&ctx, Path::new("/tmp/d"), true, &[std::path::PathBuf::from("/hdr")]);
        assert!(args.contains(&"-D_POSIX_C_SOURCE=200809L".to_string()));
        assert!(args.contains(&"-DCARAT_PURE".to_string()));
        assert!(args.contains(&"-DCARAT_SPEC_SMALL_CAP=4".to_string()));
        assert!(args.contains(&"/rt/include".to_string()));
        assert!(args.contains(&"/hdr".to_string()));
        assert!(!args.contains(&"include".to_string()));
        assert!(!args.contains(&"examples".to_string()));
    }

    #[test]
    fn run_harness_bin_abnormal_exit_returns_unknown_not_clear() {
        let obj = serde_json::Map::new();
        let secs = || 0.01;
        let v = run_harness_bin(Path::new("/usr/bin/false"), &["bytebuf_join"], &secs, &obj);
        assert_eq!(v.get("verdict").and_then(|x| x.as_str()), Some("unknown"));
        assert!(v
            .get("why")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .contains("exited abnormally"));
        assert_eq!(HARNESS_ASAN_OPTIONS, "detect_leaks=0");
    }

    #[test]
    fn run_harness_bin_clean_exit_returns_clear() {
        let obj = serde_json::Map::new();
        let secs = || 0.01;
        let v = run_harness_bin(Path::new("/usr/bin/true"), &["bytebuf_join"], &secs, &obj);
        assert_eq!(v.get("verdict").and_then(|x| x.as_str()), Some("clear"));
    }

    #[test]
    fn stage2_diff_files_handles_unsupported_module_without_global_config() {
        let ctx = RequestCtx {
            work_dir: std::path::PathBuf::from("/tmp/w"),
            facts_dir: std::path::PathBuf::from("/tmp/w/facts"),
            spec_dir: std::path::PathBuf::from("/tmp/w/spec"),
            include_dirs: vec!["/rt/include".to_string()],
            include_dir: "/rt/include".to_string(),
            runtime_dir: "/rt/src".to_string(),
            ledger_path: std::path::PathBuf::from("/tmp/w/ledger.json"),
            small_cap: None,
            no_facts_cache: true,
            analysis_cc: "clang".to_string(),
            extractor_plugin: "plugin.so".to_string(),
            cbmc: "cbmc".to_string(),
            zig: "zig".to_string(),
            wasmtime: "wasmtime".to_string(),
            datum_root: std::path::PathBuf::from("/root"),
        };
        let empty_facts: FactsDoc = serde_json::from_value(json!({
            "schema": "carat.facts/1",
            "module": "port",
            "file": "examples/port.c",
            "header": "examples/port.h",
            "habit_hash": "0000000000000000",
            "functions": [],
            "declarations": [],
            "bodies": [],
            "records": [],
            "enums": [],
            "globals": [],
            "datum": { "hash": "0000000000000000", "items": [] },
            "macros": [],
            "preprocessor": { "include_guard": false, "header_conditionals": 0, "includes": [], "feature_test_macros": [] },
            "claims": { "evidence_floor": null, "laws": [], "invariants": [], "totals": [], "generators": [] },
            "diagnostics": []
        }))
        .unwrap();
        let m = crate::program::facts_to_module(empty_facts);
        let v = stage2_diff_files(&m, Path::new("examples/port.c"), Path::new("examples/port.c"), &ctx);
        assert_eq!(v.get("verdict").and_then(|x| x.as_str()), Some("unknown"));
        assert_eq!(v.get("module").and_then(|x| x.as_str()), Some("port"));
    }
}
