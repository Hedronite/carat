use crate::config::CaratConfig;
use crate::facts::{load_facts, FactsDoc};
use crate::program::{
    claims_of, default_files, facts_to_module, fn_params_from_facts, fn_ret_from_facts,
    slices_from_facts, structs_from_facts, Fn, Module, Program,
};
use rayon::prelude::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const PROVE_TIMEOUT_MS: u64 = 300_000;
const SPEC_BOUND: usize = 8;
const SPEC_TIMEOUT_MS: u64 = 25_000;
const SPEC_ARRAY: usize = 3;

const SPEC_PRELUDE: &str = "static int carat_spec_bytes_eq(const uint8_t *a, const uint8_t *b, size_t n) {\n  for (size_t i = 0; i < n; i++) { if (a[i] != b[i]) return 0; }\n  return 1;\n}";

fn owns(mod_name: &str, t: &str) -> bool {
    t == mod_name || t.starts_with(&format!("{mod_name}_"))
}

fn strip_const(s: &str) -> String {
    s.replace("const", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_cv(s: &str) -> String {
    s.replace("const", "")
        .replace("volatile", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_byte_ptr(s: &str) -> bool {
    matches!(
        s,
        "uint8_t *" | "uint8_t*" | "void *" | "void*" | "char *" | "char*" | "unsigned char *" | "unsigned char*"
    )
}

#[derive(Clone)]
struct Ctx<'a> {
    mod_name: &'a str,
    inv_name: Option<&'a str>,
    gen: Option<(String, Vec<(String, String)>)>,
    owned: &'a str,
    bound: Option<usize>,
    slices: &'a HashMap<String, (String, String)>,
    structs: &'a HashMap<String, Vec<(String, String, Option<String>)>>,
}

struct Arg {
    decl: String,
    use_expr: String,
    post: Option<String>,
}

fn len_assume(n: &str, ctx: &Ctx) -> String {
    let b = ctx
        .bound
        .map(|b| format!(" && {n} <= {b}"))
        .unwrap_or_default();
    format!("__CPROVER_assume({n} <= ((size_t)1 << 40){b});")
}

fn gen_args(ps: &[(String, String)], ctx: &Ctx, fresh: &mut usize) -> Vec<Arg> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < ps.len() {
        let (_, t) = &ps[i];
        let nx = ps.get(i + 1);
        let base = strip_const(t);
        if is_byte_ptr(&base) {
            if let Some((_, nt)) = nx {
                if strip_const(nt) == "size_t" {
                    let v = format!("g{}", *fresh);
                    *fresh += 1;
                    out.push(Arg {
                        decl: format!(
                            "size_t {v}_n; {} uint8_t *{v}_p = malloc({v}_n); __CPROVER_assume({v}_p != 0);",
                            len_assume(&format!("{v}_n"), ctx)
                        ),
                        use_expr: format!("{v}_p"),
                        post: None,
                    });
                    out.push(Arg {
                        decl: String::new(),
                        use_expr: format!("{v}_n"),
                        post: None,
                    });
                    i += 2;
                    continue;
                }
            }
        }
        out.push(gen_arg(ctx, t, fresh));
        i += 1;
    }
    out
}

fn gen_arg(ctx: &Ctx, t: &str, fresh: &mut usize) -> Arg {
    let v = format!("g{}", *fresh);
    *fresh += 1;
    let base = strip_const(t);
    let arr_re = Regex::new(r"^(.*)\[(\w+)\]$").unwrap();
    if let Some(cap) = arr_re.captures(&base) {
        return Arg {
            decl: format!("{} {v}[{}];", cap[1].trim(), &cap[2]),
            use_expr: v,
            post: None,
        };
    }
    if base != "carat_untrusted_bytes" {
        if let Some(sl) = ctx.slices.get(&base) {
            return Arg {
                decl: format!(
                    "size_t {v}_n; {} uint8_t *{v}_p = malloc({v}_n); __CPROVER_assume({v}_p != 0); {base} {v} = {{.{} = {v}_p, .{} = {v}_n}};",
                    len_assume(&format!("{v}_n"), ctx),
                    sl.0,
                    sl.1
                ),
                use_expr: v,
                post: None,
            };
        }
    }
    if base == "carat_untrusted_bytes" {
        return Arg {
            decl: format!(
                "size_t {v}_n; {} uint8_t *{v}_p = malloc({v}_n); __CPROVER_assume({v}_p != 0); carat_untrusted_bytes {v} = carat_untrusted({v}_p, {v}_n);",
                len_assume(&format!("{v}_n"), ctx)
            ),
            use_expr: v,
            post: None,
        };
    }
    let is_ptr = base.ends_with('*');
    let ty = if is_ptr {
        base[..base.len() - 1].trim()
    } else {
        base.as_str()
    };
    if owns(ctx.mod_name, ty) {
        let mutable = is_ptr && !t.contains("const");
        let use_expr = if is_ptr {
            format!("&{v}")
        } else {
            v.clone()
        };
        let post = if mutable { Some(v.clone()) } else { None };
        if ctx.owned == "fresh" {
            return Arg {
                decl: format!("{ty} {v};"),
                use_expr,
                post,
            };
        }
        if let Some((ref gname, ref gparams)) = ctx.gen {
            let sub_ctx = Ctx {
                gen: None,
                owned: "gen",
                ..*ctx
            };
            let ga = if gparams.len() > 1 {
                gen_args(&gparams[1..], &sub_ctx, fresh)
            } else {
                Vec::new()
            };
            let decls: Vec<&str> = ga.iter().map(|a| a.decl.as_str()).collect();
            let uses: String = ga.iter().map(|a| format!(", {}", a.use_expr)).collect();
            return Arg {
                decl: format!("{ty} {v}; {} {gname}(&{v}{uses});", decls.join(" ")),
                use_expr,
                post,
            };
        }
        let inv = ctx
            .inv_name
            .map(|n| format!(" __CPROVER_assume({n}(&{v}));"))
            .unwrap_or_default();
        return Arg {
            decl: format!("{ty} {v};{inv}"),
            use_expr,
            post,
        };
    }
    if is_ptr {
        let valid = if ty == "carat_instant" {
            format!(" __CPROVER_assume(carat_instant_valid({v}));")
        } else {
            String::new()
        };
        return Arg {
            decl: format!("{ty} {v};{valid}"),
            use_expr: format!("&{v}"),
            post: None,
        };
    }
    let valid = if base == "carat_instant" {
        format!(" __CPROVER_assume(carat_instant_valid({v}));")
    } else {
        String::new()
    };
    Arg {
        decl: format!("{base} {v};{valid}"),
        use_expr: v,
        post: None,
    }
}

fn driver_body(m: &Module, kind: &str, cname: &str, ctx: &Ctx, fresh: &mut usize) -> String {
    if kind == "law" {
        let ps = gen_args(&fn_params_from_facts(&m.facts, cname), ctx, fresh);
        let decls: Vec<&str> = ps.iter().map(|x| x.decl.as_str()).collect();
        let uses: Vec<&str> = ps.iter().map(|x| x.use_expr.as_str()).collect();
        return format!(
            "{}\n  __CPROVER_assert({cname}({}), \"{cname}\");",
            decls.join("\n  "),
            uses.join(", ")
        );
    }
    if kind == "total" {
        let ps = gen_args(&fn_params_from_facts(&m.facts, cname), ctx, fresh);
        let decls: Vec<&str> = ps.iter().map(|x| x.decl.as_str()).collect();
        let uses: Vec<&str> = ps.iter().map(|x| x.use_expr.as_str()).collect();
        return format!(
            "{}\n  (void){cname}({});",
            decls.join("\n  "),
            uses.join(", ")
        );
    }
    let establish = cname.ends_with(":establish");
    let is_ctor = |f: &Fn| f.name.ends_with("_new") || f.name.ends_with("_init");
    let list: Vec<&Fn> = m
        .fns
        .iter()
        .filter(|f| {
            !f.internal
                && if establish {
                    is_ctor(f)
                } else {
                    !is_ctor(f)
                        && fn_params_from_facts(&m.facts, &f.name).iter().any(|(_, t)| {
                            t.ends_with('*')
                                && !t.contains("const")
                                && owns(&m.name, t[..t.len() - 1].trim())
                        })
                }
        })
        .collect();
    let inv = ctx.inv_name.unwrap_or("1");
    let parts: Vec<String> = list
        .iter()
        .map(|f| {
            let sub_ctx = Ctx {
                owned: if establish { "fresh" } else { "gen" },
                ..ctx.clone()
            };
            let args = gen_args(&fn_params_from_facts(&m.facts, &f.name), &sub_ctx, fresh);
            let decls: Vec<&str> = args.iter().map(|a| a.decl.as_str()).collect();
            let uses: Vec<&str> = args.iter().map(|a| a.use_expr.as_str()).collect();
            let call = format!("{}({})", f.name, uses.join(", "));
            let posts: Vec<String> = args
                .iter()
                .filter_map(|a| a.post.as_ref().map(|p| format!("{inv}(&{p})")))
                .collect();
            let posts_s = if posts.is_empty() {
                "1".to_string()
            } else {
                posts.join(" && ")
            };
            let ret = fn_ret_from_facts(&m.facts, &f.name);
            let guard_ok = if establish && ret != "void" {
                format!("if ({call} == 0)")
            } else {
                format!("(void){call};")
            };
            format!(
                "{{ {}\n    {guard_ok} __CPROVER_assert({posts_s}, \"{inv} after {}\"); }}",
                decls.join(" "),
                f.name
            )
        })
        .collect();
    if parts.is_empty() {
        "/* VACUOUS */".to_string()
    } else {
        parts.join("\n  ")
    }
}

struct CbmcParsed {
    reached: bool,
    failed: Vec<String>,
    has_unknown: bool,
    no_body: Vec<String>,
    has_results: bool,
}

fn parse_cbmc_json(out: &str) -> CbmcParsed {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(out) else {
        return CbmcParsed {
            reached: false,
            failed: Vec::new(),
            has_unknown: false,
            no_body: Vec::new(),
            has_results: false,
        };
    };
    let mut results = Vec::new();
    let mut no_body = Vec::new();
    for item in &items {
        if let Some(Value::Array(arr)) = item.get("result") {
            results.extend(arr.iter().cloned());
        }
        if let Some(msg) = item.get("messageText").and_then(|v| v.as_str()) {
            if msg.contains("no body for") {
                if let Some(last) = msg.split_whitespace().last() {
                    let clean = last.trim_matches(|c| c == '\'' || c == '"').to_string();
                    if !clean.is_empty() && !no_body.contains(&clean) {
                        no_body.push(clean);
                    }
                }
            }
        }
    }
    let mut reached = false;
    let mut failed = Vec::new();
    let mut has_unknown = false;
    for r in &results {
        let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if status == "UNKNOWN" {
            has_unknown = true;
        }
        if status == "FAILURE" {
            let desc = r.get("description").and_then(|v| v.as_str()).unwrap_or("");
            if desc == "carat_reach" {
                reached = true;
            } else {
                let prop = r.get("property").and_then(|v| v.as_str()).unwrap_or("");
                let line = r
                    .get("sourceLocation")
                    .and_then(|sl| sl.get("line"))
                    .and_then(|v| {
                        v.as_u64()
                            .map(|n| n.to_string())
                            .or_else(|| v.as_str().map(|s| s.to_string()))
                    })
                    .unwrap_or_else(|| "?".to_string());
                failed.push(format!("{prop}: line {line} {desc}"));
            }
        }
    }
    CbmcParsed {
        reached,
        failed,
        has_unknown,
        no_body,
        has_results: !results.is_empty(),
    }
}

struct CbmcRun {
    err: String,
    secs: f64,
    reached: bool,
    failed: Vec<String>,
    has_unknown: bool,
    no_body: Vec<String>,
    has_results: bool,
    timed_out: bool,
    unwind_only: bool,
}

fn run_cbmc_cmd(files: &[String], checks: bool, defs: &[&str], unwind: usize, timeout_ms: u64) -> CbmcRun {
    let t0 = Instant::now();
    let cfg = CaratConfig::get();
    let mut cmd = Command::new(&cfg.cbmc);
    cmd.args(files)
        .args(cfg.include_args())
        .args(defs)
        .args(["--function", "carat_harness"]);
    if checks {
        cmd.args([
            "--bounds-check",
            "--pointer-check",
            "--signed-overflow-check",
            "--unsigned-overflow-check",
            "--undefined-shift-check",
            "--div-by-zero-check",
            "--conversion-check",
        ]);
    }
    cmd.args([
        "--unwind",
        &unwind.to_string(),
        "--unwinding-assertions",
        "--no-standard-checks",
        "--object-bits",
        "16",
        "--sat-solver",
        "cadical",
        "--json-ui",
        "--c23",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return CbmcRun {
                err: e.to_string(),
                secs: 0.0,
                reached: false,
                failed: Vec::new(),
                has_unknown: false,
                no_body: Vec::new(),
                has_results: false,
                timed_out: false,
                unwind_only: false,
            }
        }
    };

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(ref mut s) = stdout_pipe {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(ref mut s) = stderr_pipe {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });

    let timeout = Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if t0.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }
    let out_bytes = out_handle.join().unwrap_or_default();
    let err_bytes = err_handle.join().unwrap_or_default();
    let secs = t0.elapsed().as_secs_f64();
    let out = String::from_utf8_lossy(&out_bytes).to_string();
    let err = String::from_utf8_lossy(&err_bytes).to_string();
    let parsed = parse_cbmc_json(&out);
    let unwind_only = !timed_out
        && !parsed.failed.is_empty()
        && parsed.failed.iter().all(|x| x.contains("unwind"));
    CbmcRun {
        err,
        secs,
        reached: parsed.reached,
        failed: parsed.failed,
        has_unknown: parsed.has_unknown,
        no_body: parsed.no_body,
        has_results: parsed.has_results,
        timed_out,
        unwind_only,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LedgerEntry {
    module: String,
    claim: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    grade: String,
    route: String,
    seconds: f64,
    datum: Option<String>,
    habit: String,
    failures: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub fn run_prove(p: &Program, all_facts: &[FactsDoc], only: &[String], stale_only: bool) -> Result<i32, String> {
    let cfg = CaratConfig::get();
    fs::create_dir_all(cfg.prove_dir()).map_err(|e| e.to_string())?;
    if let Some(parent) = cfg.ledger_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let ledger_path = cfg.ledger_path.clone();
    let mut ledger: Vec<LedgerEntry> = if ledger_path.exists() {
        fs::read_to_string(&ledger_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let slices = slices_from_facts(all_facts);
    let structs = structs_from_facts(all_facts);

    struct Job<'a> {
        m: &'a Module,
        kind: &'static str,
        cname: String,
        cstatus: Option<String>,
        hdr: String,
        inv_name: Option<String>,
        gen: Option<(String, Vec<(String, String)>)>,
        dh: Option<String>,
        hh: String,
    }

    let mut jobs = Vec::new();
    for m in &p.modules {
        let Some(ref hdr) = m.header else { continue };
        if !only.is_empty() && !only.contains(&m.name) {
            continue;
        }
        let claims = claims_of(m);
        if claims.is_empty() {
            continue;
        }
        let inv_name = m.facts.claims.invariants.first().cloned();
        let dh = m.facts.datum.hash.clone();
        let hh = m.facts.habit_hash.clone();
        let gen = m.facts.claims.generators.first().map(|g| {
            (
                g.name.clone(),
                fn_params_from_facts(&m.facts, &g.name),
            )
        });
        for (kind, cname, cstatus) in claims {
            if stale_only {
                if let Some(old) = ledger.iter().find(|x| x.module == m.name && x.claim == cname) {
                    if old.datum == dh && old.habit == hh {
                        continue;
                    }
                }
            }
            jobs.push(Job {
                m,
                kind,
                cname,
                cstatus,
                hdr: hdr.clone(),
                inv_name: inv_name.clone(),
                gen: gen.clone(),
                dh: dh.clone(),
                hh: hh.clone(),
            });
        }
    }

    let results: Vec<LedgerEntry> = jobs
        .par_iter()
        .map(|job| {
            let ctx = Ctx {
                mod_name: &job.m.name,
                inv_name: job.inv_name.as_deref(),
                gen: job.gen.clone(),
                owned: "gen",
                bound: None,
                slices: &slices,
                structs: &structs,
            };
            let write_h = |c: &Ctx, tag: &str| -> (String, bool) {
                let mut fresh = 0usize;
                let body = driver_body(job.m, job.kind, &job.cname, c, &mut fresh);
                let clean_c = job.cname.replace(':', "_");
                let hf = cfg.prove_dir().join(format!("{}__{clean_c}{tag}.c", job.m.name)).to_string_lossy().into_owned();
                let hdr_base = Path::new(&job.hdr).file_name().unwrap().to_str().unwrap();
                let content = format!(
                    "#include <stdint.h>\n#include <stdlib.h>\n#include \"{hdr_base}\"\nvoid carat_harness(void) {{\n  {body}\n  __CPROVER_assert(0, \"carat_reach\");\n}}\n"
                );
                let _ = fs::write(&hf, content);
                let vac = body.contains("/* VACUOUS */");
                (hf, vac)
            };
            let (hf, vacuous) = write_h(&ctx, "");
            let mut res = run_cbmc_cmd(&[hf, job.m.file.clone()], true, &[], 300, PROVE_TIMEOUT_MS);
            let mut grade = if res.timed_out {
                "assumed"
            } else if res.reached && res.failed.is_empty() && !vacuous && !res.has_unknown {
                "proven"
            } else if !res.failed.is_empty() {
                "refuted"
            } else {
                "assumed"
            }
            .to_string();
            let gen_note = job
                .gen
                .as_ref()
                .map(|(n, _)| format!(", states from {n}"))
                .unwrap_or_default();
            let mut route = format!(
                "cbmc 6.11 (bit-precise, cadical, loops fully unwound, objects <= 1 TiB{gen_note})"
            );
            let mut secs = res.secs;
            for bound in [64usize, 16usize] {
                if !(res.unwind_only || res.timed_out) {
                    break;
                }
                let why = if res.timed_out {
                    "the larger proof timed out"
                } else {
                    "a loop without an invariant"
                };
                let b_ctx = Ctx {
                    bound: Some(bound),
                    ..ctx.clone()
                };
                let (bhf, _) = write_h(&b_ctx, &format!("__bounded{bound}"));
                let unwind = bound + if bound == 16 { 4 } else { 6 };
                let rb = run_cbmc_cmd(&[bhf, job.m.file.clone()], true, &[], unwind, PROVE_TIMEOUT_MS);
                secs += rb.secs;
                if rb.reached && rb.failed.is_empty() && !rb.timed_out {
                    grade = "checked".to_string();
                    route.push_str(&format!(
                        "; bounded to lengths <= {bound}, loops <= {unwind} ({why})"
                    ));
                    res = rb;
                    break;
                }
                if !rb.failed.is_empty() && !rb.timed_out {
                    if !rb.unwind_only {
                        grade = "refuted".to_string();
                    }
                    res = rb;
                    if !res.unwind_only {
                        break;
                    }
                } else {
                    grade = "assumed".to_string();
                    res = rb;
                }
            }
            let failed: Vec<String> = res.failed.iter().take(4).cloned().collect();
            let unreachable = !res.reached && res.failed.is_empty() && res.has_results;
            let error = if grade == "proven" || grade == "checked" || !failed.is_empty() {
                None
            } else if res.timed_out {
                Some(format!(
                    "timed out after {}s, also with lengths <= 64 and <= 16",
                    PROVE_TIMEOUT_MS / 1000
                ))
            } else if vacuous {
                Some("no function to check this claim against (vacuous)".to_string())
            } else if unreachable {
                Some("the driver's end is unreachable: its assumptions contradict (vacuous)".to_string())
            } else {
                let lines: Vec<&str> = res.err.lines().collect();
                let start = lines.len().saturating_sub(5);
                Some(lines[start..].join(" "))
            };
            let entry = LedgerEntry {
                module: job.m.name.clone(),
                claim: job.cname.clone(),
                kind: job.kind.to_string(),
                status: job.cstatus.clone(),
                grade: grade.clone(),
                route,
                seconds: (secs * 100.0).round() / 100.0,
                datum: job.dh.clone(),
                habit: job.hh.clone(),
                failures: failed.clone(),
                error: error.clone(),
            };
            let fail_s = if failed.is_empty() {
                String::new()
            } else {
                format!("  {}", failed.join(" | "))
            };
            let err_s = error
                .as_ref()
                .map(|e| format!("  {e}"))
                .unwrap_or_default();
            println!(
                "{:<8} {}.{}  ({}s){fail_s}{err_s}",
                grade, job.m.name, job.cname, entry.seconds
            );
            entry
        })
        .collect();

    for entry in results {
        ledger.retain(|x| !(x.module == entry.module && x.claim == entry.claim));
        ledger.push(entry);
    }
    let s = serde_json::to_string_pretty(&ledger).map_err(|e| e.to_string())?;
    fs::write(&ledger_path, format!("{s}\n")).map_err(|e| e.to_string())?;
    Ok(0)
}

#[derive(Deserialize, Serialize, Clone)]
pub struct MutantInput {
    pub module: String,
    pub file: String,
    pub line: u64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

fn cbmc_files(files: &[String], checks: bool, defs: &[&str]) -> CbmcRun {
    let short = run_cbmc_cmd(files, checks, defs, SPEC_BOUND + 4, SPEC_TIMEOUT_MS);
    if short.unwind_only {
        run_cbmc_cmd(files, checks, defs, 300, SPEC_TIMEOUT_MS)
    } else {
        short
    }
}

fn ptr_eq(a: &str, b: &str) -> String {
    format!("((({a}) == 0) == (({b}) == 0) && __CPROVER_POINTER_OFFSET({a}) == __CPROVER_POINTER_OFFSET({b}))")
}

fn obs_eq(ty: &str, a: &str, b: &str, ctx: &Ctx, depth: usize) -> String {
    let base = strip_cv(ty);
    if let Some(sl) = ctx.slices.get(&base) {
        return format!(
            "({a}.{} == {b}.{} && carat_spec_bytes_eq({a}.{}, {b}.{}, {a}.{}))",
            sl.1, sl.1, sl.0, sl.0, sl.1
        );
    }
    if base.ends_with('*') {
        return ptr_eq(a, b);
    }
    if depth < 4 {
        if let Some(fs) = ctx.structs.get(&base) {
            if fs.is_empty() {
                return "1".to_string();
            }
            let parts: Vec<String> = fs
                .iter()
                .map(|(ft, fnm, arr)| {
                    if arr.is_some() {
                        format!("memcmp({a}.{fnm}, {b}.{fnm}, sizeof {a}.{fnm}) == 0")
                    } else {
                        obs_eq(ft, &format!("{a}.{fnm}"), &format!("{b}.{fnm}"), ctx, depth + 1)
                    }
                })
                .collect();
            return parts.join(" && ");
        }
    }
    format!("{a} == {b}")
}

struct World {
    decl_a: Vec<String>,
    decl_b: Vec<String>,
    use_a: Vec<String>,
    use_b: Vec<String>,
    post: Vec<String>,
    unmodelled: Option<String>,
}

type ObsFn<'a> = &'a dyn std::ops::Fn(&str, &str, &str, &mut usize) -> (Vec<String>, Vec<String>, Vec<String>, Option<String>);

fn two_worlds(ps: &[(String, String)], ctx: &Ctx, observers: ObsFn<'_>, fresh: &mut usize) -> World {
    let mut w = World {
        decl_a: Vec::new(),
        decl_b: Vec::new(),
        use_a: Vec::new(),
        use_b: Vec::new(),
        post: Vec::new(),
        unmodelled: None,
    };
    let arr_re = Regex::new(r"^(.*)\[(\w+)\]$").unwrap();
    let mut i = 0;
    while i < ps.len() {
        let (_, t) = &ps[i];
        let nx = ps.get(i + 1);
        let base = strip_const(t);
        let mutable = !t.contains("const");
        let v = format!("g{}", *fresh);
        *fresh += 1;

        if is_byte_ptr(&base) {
            if let Some((_, nt)) = nx {
                if strip_const(nt) == "size_t" {
                    w.decl_a.push(format!(
                        "uint8_t {v}_p[{SPEC_BOUND}]; size_t {v}_n; __CPROVER_assume({v}_n <= {SPEC_BOUND});"
                    ));
                    w.decl_b.push(format!(
                        "uint8_t {v}_q[{SPEC_BOUND}]; memcpy({v}_q, {v}_p, {SPEC_BOUND});"
                    ));
                    w.use_a.push(format!("{v}_p"));
                    w.use_a.push(format!("{v}_n"));
                    w.use_b.push(format!("{v}_q"));
                    w.use_b.push(format!("{v}_n"));
                    if mutable {
                        w.post.push(format!("memcmp({v}_p, {v}_q, {SPEC_BOUND}) == 0"));
                    }
                    i += 2;
                    continue;
                }
            }
        }
        if base.ends_with('*') && !is_byte_ptr(&base) && !owns(ctx.mod_name, base[..base.len() - 1].trim()) {
            if let Some((_, nt)) = nx {
                if strip_const(nt) == "size_t" {
                    let et = base[..base.len() - 1].trim();
                    let Some(esl) = ctx.slices.get(et) else {
                        w.unmodelled = Some(format!("a ({base}, size_t) pair is not modelled"));
                        return w;
                    };
                    w.decl_a.push(format!(
                        "uint8_t {v}_bytes[{SPEC_ARRAY}][{SPEC_BOUND}]; {et} {v}[{SPEC_ARRAY}]; for (size_t k = 0; k < {SPEC_ARRAY}; k++) {{ size_t len; __CPROVER_assume(len <= {SPEC_BOUND}); {v}[k] = ({et}){{.{0} = {v}_bytes[k], .{1} = len}}; }} size_t {v}_n; __CPROVER_assume({v}_n <= {SPEC_ARRAY});",
                        esl.0, esl.1
                    ));
                    w.use_a.push(v.clone());
                    w.use_a.push(format!("{v}_n"));
                    w.use_b.push(v.clone());
                    w.use_b.push(format!("{v}_n"));
                    i += 2;
                    continue;
                }
            }
        }
        if let Some(cap) = arr_re.captures(&base) {
            let elem = cap[1].trim();
            let sz = &cap[2];
            w.decl_a.push(format!("{elem} {v}[{sz}];"));
            w.decl_b.push(format!(
                "{elem} {v}_b[{sz}]; __CPROVER_array_copy({v}_b, {v});"
            ));
            w.use_a.push(v.clone());
            w.use_b.push(format!("{v}_b"));
            if mutable {
                w.post.push(format!("__CPROVER_array_equal({v}, {v}_b)"));
            }
            i += 1;
            continue;
        }
        if base != "carat_untrusted_bytes" {
            if let Some(sl) = ctx.slices.get(&base) {
                w.decl_a.push(format!(
                    "uint8_t {v}_p[{SPEC_BOUND}]; size_t {v}_n; __CPROVER_assume({v}_n <= {SPEC_BOUND}); {base} {v} = {{.{} = {v}_p, .{} = {v}_n}};",
                    sl.0, sl.1
                ));
                w.use_a.push(v.clone());
                w.use_b.push(v);
                i += 1;
                continue;
            }
        }
        if base == "carat_untrusted_bytes" {
            w.decl_a.push(format!(
                "uint8_t {v}_p[{SPEC_BOUND}]; size_t {v}_n; __CPROVER_assume({v}_n <= {SPEC_BOUND}); carat_untrusted_bytes {v} = carat_untrusted({v}_p, {v}_n);"
            ));
            w.use_a.push(v.clone());
            w.use_b.push(v);
            i += 1;
            continue;
        }
        let is_ptr = base.ends_with('*');
        let ty = if is_ptr {
            base[..base.len() - 1].trim()
        } else {
            base.as_str()
        };
        if owns(ctx.mod_name, ty) {
            if let Some((ref gname, ref gparams)) = ctx.gen {
                let sub_ctx = Ctx {
                    gen: None,
                    ..*ctx
                };
                let g = two_worlds(
                    if gparams.len() > 1 { &gparams[1..] } else { &[] },
                    &sub_ctx,
                    &|_, _, _, _| (Vec::new(), Vec::new(), Vec::new(), None),
                    fresh,
                );
                if g.unmodelled.is_some() {
                    w.unmodelled = g.unmodelled;
                    return w;
                }
                let ua: String = g.use_a.iter().map(|u| format!(", {u}")).collect();
                let ub: String = g.use_b.iter().map(|u| format!(", {u}")).collect();
                w.decl_a.push(format!(
                    "{} {ty} {v}; {gname}(&{v}{ua});",
                    g.decl_a.join(" ")
                ));
                w.decl_b.push(format!(
                    "{} {ty} {v}_b; {gname}(&{v}_b{ub});",
                    g.decl_b.join(" ")
                ));
                w.post.extend(g.post);
            } else {
                if ctx
                    .structs
                    .get(ty)
                    .map(|fs| fs.iter().any(|(ft, _, _)| ft.trim().ends_with('*')))
                    .unwrap_or(false)
                {
                    w.unmodelled = Some(format!("{ty} owns memory and its datum has no CARAT_GENERATOR"));
                    return w;
                }
                let inv = ctx
                    .inv_name
                    .map(|n| format!(" __CPROVER_assume({n}(&{v}));"))
                    .unwrap_or_default();
                w.decl_a.push(format!("{ty} {v};{inv}"));
                w.decl_b.push(format!("{ty} {v}_b = {v};"));
            }
            if is_ptr {
                w.use_a.push(format!("&{v}"));
                w.use_b.push(format!("&{v}_b"));
                if mutable {
                    let (da, db, checks, unm) = observers(ty, &v, &format!("{v}_b"), fresh);
                    if unm.is_some() {
                        w.unmodelled = unm;
                        return w;
                    }
                    w.decl_a.extend(da);
                    w.decl_b.extend(db);
                    if checks.is_empty() {
                        w.post.push(obs_eq(ty, &v, &format!("{v}_b"), ctx, 0));
                    } else {
                        w.post.extend(checks);
                    }
                }
            } else {
                w.use_a.push(v.clone());
                w.use_b.push(format!("{v}_b"));
            }
            i += 1;
            continue;
        }
        let valid = if ty == "carat_instant" {
            format!(" __CPROVER_assume(carat_instant_valid({v}));")
        } else {
            String::new()
        };
        if is_ptr {
            w.decl_a.push(format!("{ty} {v};{valid}"));
            w.decl_b.push(format!("{ty} {v}_b = {v};"));
            w.use_a.push(format!("&{v}"));
            w.use_b.push(format!("&{v}_b"));
            if mutable {
                w.post.push(obs_eq(ty, &v, &format!("{v}_b"), ctx, 0));
            }
        } else {
            w.decl_a.push(format!("{base} {v};{valid}"));
            w.use_a.push(v.clone());
            w.use_b.push(v);
        }
        i += 1;
    }
    w
}

static SPEC_SEQ: AtomicUsize = AtomicUsize::new(0);

fn spec_check(p: &Program, all_facts: &[FactsDoc], mutant: &MutantInput) -> Value {
    let t0 = Instant::now();
    let secs = || (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    let mut out = serde_json::to_value(mutant).unwrap();
    let obj = out.as_object_mut().unwrap();

    let Some(m) = p.modules.iter().find(|x| x.name == mutant.module) else {
        obj.insert("verdict".into(), Value::String("no-claims".into()));
        obj.insert("seconds".into(), serde_json::json!(secs()));
        return out;
    };
    let claims = claims_of(m);
    let Some(ref hdr) = m.header else {
        obj.insert("verdict".into(), Value::String("no-claims".into()));
        obj.insert("seconds".into(), serde_json::json!(secs()));
        return out;
    };
    if claims.is_empty() {
        obj.insert("verdict".into(), Value::String("no-claims".into()));
        obj.insert("seconds".into(), serde_json::json!(secs()));
        return out;
    }

    let slices = slices_from_facts(all_facts);
    let structs = structs_from_facts(all_facts);
    let inv_name = m.facts.claims.invariants.first().cloned();
    let gen = m.facts.claims.generators.first().map(|g| {
        (
            g.name.clone(),
            fn_params_from_facts(&m.facts, &g.name),
        )
    });
    let uses_tasks = m
        .facts
        .preprocessor
        .includes
        .iter()
        .any(|i| i.target == "carat_task.h");
    let extra: Vec<String> = if uses_tasks {
        vec![CaratConfig::get().runtime_task_c()]
    } else {
        Vec::new()
    };
    let mut owned_defs: Vec<String> = if uses_tasks {
        vec!["-DCARAT_PURE".to_string()]
    } else {
        Vec::new()
    };
    // G0: opt-in CARAT_SPEC_SMALL_CAP forwarded as a CBMC harness define.
    // Default (unset) is byte-identical to before the knob existed.
    if let Some(n) = CaratConfig::get().spec_small_cap {
        owned_defs.push(format!("-DCARAT_SPEC_SMALL_CAP={n}"));
    }
    let defs: Vec<&str> = owned_defs.iter().map(String::as_str).collect();
    let dir = CaratConfig::get().spec_dir().join(&mutant.module).to_string_lossy().into_owned();
    let _ = fs::create_dir_all(&dir);
    let parent_name = Path::new(&mutant.file)
        .parent()
        .and_then(|x| x.file_name())
        .and_then(|x| x.to_str())
        .unwrap_or("mut");
    let seq = SPEC_SEQ.fetch_add(1, Ordering::Relaxed);
    let tag = format!("{parent_name}_{}_{seq}", mutant.line);
    let hit = m
        .facts
        .functions
        .iter()
        .find(|fn_| {
            fn_.body_range
                .as_ref()
                .map(|br| {
                    br.file == m.file && br.start_line <= mutant.line && mutant.line <= br.end_line
                })
                .unwrap_or(false)
        })
        .map(|fn_| fn_.name.clone());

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
        .filter(|d| d.file == *hdr)
        .map(|d| d.name.as_str())
        .collect();
    let pub_all: Vec<&Fn> = m
        .fns
        .iter()
        .filter(|f| !f.internal && hdr_decls.contains(f.name.as_str()))
        .collect();
    let mut pub_fns: Vec<&Fn> = if let Some(ref h) = hit {
        pub_all
            .iter()
            .copied()
            .filter(|f| reaches(&m.fns, f, h, &mut HashSet::new()))
            .collect()
    } else {
        pub_all.clone()
    };
    if let Some(ref h) = hit {
        if pub_fns.is_empty() {
            obj.insert("verdict".into(), Value::String("equivalent".into()));
            obj.insert("why".into(), Value::String(format!("no public function reaches {h}")));
            obj.insert("mutated".into(), Value::String(h.clone()));
            obj.insert("seconds".into(), serde_json::json!(secs()));
            return out;
        }
    }

    let ctx = Ctx {
        mod_name: &m.name,
        inv_name: inv_name.as_deref(),
        gen,
        owned: "gen",
        bound: Some(SPEC_BOUND),
        slices: &slices,
        structs: &structs,
    };
    let hdr_base = Path::new(hdr).file_name().unwrap().to_str().unwrap();
    let mut undecided = Vec::new();
    for (ckind, cname, _) in &claims {
        if *ckind == "total" && !pub_fns.iter().any(|f| f.name == *cname) {
            continue;
        }
        let mut fresh = 0usize;
        let body = driver_body(m, ckind, cname, &ctx, &mut fresh);
        if body.contains("/* VACUOUS */") {
            continue;
        }
        let hf = format!("{dir}/{tag}__{}.c", cname.replace(':', "_"));
        let _ = fs::write(
            &hf,
            format!(
                "#include <stdint.h>\n#include <stdlib.h>\n#include \"{hdr_base}\"\nvoid carat_harness(void) {{\n  {body}\n  __CPROVER_assert(0, \"carat_reach\");\n}}\n"
            ),
        );
        let mut files = vec![hf, mutant.file.clone()];
        files.extend(extra.iter().cloned());
        let res = cbmc_files(&files, true, &defs);
        if !res.failed.is_empty() {
            obj.insert("verdict".into(), Value::String("caught".into()));
            obj.insert("by".into(), Value::String(cname.clone()));
            obj.insert("witness".into(), Value::String(res.failed[0].clone()));
            if let Some(ref h) = hit {
                obj.insert("mutated".into(), Value::String(h.clone()));
            }
            obj.insert("seconds".into(), serde_json::json!(secs()));
            return out;
        }
        if res.timed_out || !res.reached {
            undecided.push(cname.clone());
        }
    }

    // Stage 2: concrete differential pre-pass. If Stage 2 finds a concrete
    // difference, short-circuit before CBMC Stage 3.
    let stage2 = crate::spec_diff::stage2_check(p, all_facts, mutant);
    if apply_stage2_result(obj, &stage2, &undecided, hit.as_deref(), secs()) {
        return out;
    }

    let names: Vec<&str> = pub_all.iter().map(|f| f.name.as_str()).collect();
    let ren = |pre: &str| -> String {
        names
            .iter()
            .map(|n| format!("#define {n} {pre}_{n}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let cwd = std::env::current_dir().unwrap();
    let orig_c = format!("{dir}/{tag}__orig.c");
    let mut_c = format!("{dir}/{tag}__mut.c");
    let _ = fs::write(
        &orig_c,
        format!("{}\n#include \"{}\"\n", ren("orig"), cwd.join(&m.file).display()),
    );
    let _ = fs::write(
        &mut_c,
        format!("{}\n#include \"{}\"\n", ren("mut"), cwd.join(&mutant.file).display()),
    );

    let observers = |ty: &str, a: &str, b: &str, fresh: &mut usize| -> (Vec<String>, Vec<String>, Vec<String>, Option<String>) {
        let mut decl_a = Vec::new();
        let mut decl_b = Vec::new();
        let mut checks = Vec::new();
        for f in pub_all.iter().filter(|x| x.has("carat:observer")) {
            let ps = fn_params_from_facts(&m.facts, &f.name);
            if ps.is_empty() || !ps[0].1.contains("const") {
                continue;
            }
            let p0_clean = ps[0].1.replace("const", "").replace('*', "").trim().to_string();
            if p0_clean != ty {
                continue;
            }
            let rty = fn_ret_from_facts(&m.facts, &f.name);
            if ps.len() == 1 {
                checks.push(obs_eq(
                    &rty,
                    &format!("orig_{}(&{a})", f.name),
                    &format!("mut_{}(&{b})", f.name),
                    &ctx,
                    0,
                ));
                continue;
            }
            let sub_ctx = Ctx {
                gen: None,
                ..ctx.clone()
            };
            let ex = two_worlds(
                &ps[1..],
                &sub_ctx,
                &|_, _, _, _| (Vec::new(), Vec::new(), Vec::new(), None),
                fresh,
            );
            if let Some(unm) = ex.unmodelled {
                return (Vec::new(), Vec::new(), Vec::new(), Some(format!("observer {}: {unm}", f.name)));
            }
            decl_a.extend(ex.decl_a);
            decl_b.extend(ex.decl_b);
            let mut args_a = vec![format!("&{a}")];
            args_a.extend(ex.use_a);
            let mut args_b = vec![format!("&{b}")];
            args_b.extend(ex.use_b);
            checks.push(obs_eq(
                &rty,
                &format!("orig_{}({})", f.name, args_a.join(", ")),
                &format!("mut_{}({})", f.name, args_b.join(", ")),
                &ctx,
                0,
            ));
            checks.extend(ex.post);
        }
        (decl_a, decl_b, checks, None)
    };

    if let Some(ref h) = hit {
        pub_fns.sort_by_key(|f| if f.name == *h { 0 } else { 1 });
    }
    let mut unknown: Option<String> = None;
    for f in &pub_fns {
        let mut fresh = 0usize;
        let w = two_worlds(&fn_params_from_facts(&m.facts, &f.name), &ctx, &observers, &mut fresh);
        if let Some(unm) = w.unmodelled {
            if unknown.is_none() {
                unknown = Some(format!("{}: {unm}", f.name));
            }
            continue;
        }
        let rty = fn_ret_from_facts(&m.facts, &f.name);
        let ret = if rty == "void" {
            format!(
                "orig_{}({});\n  mut_{}({});",
                f.name,
                w.use_a.join(", "),
                f.name,
                w.use_b.join(", ")
            )
        } else {
            format!(
                "{rty} r1 = orig_{}({});\n  {rty} r2 = mut_{}({});",
                f.name,
                w.use_a.join(", "),
                f.name,
                w.use_b.join(", ")
            )
        };
        let mut eq_parts = Vec::new();
        if rty != "void" {
            eq_parts.push(obs_eq(&rty, "r1", "r2", &ctx, 0));
        }
        eq_parts.extend(w.post);
        let eq = if eq_parts.is_empty() {
            "1".to_string()
        } else {
            eq_parts.join(" && ")
        };
        let typeofs: String = names
            .iter()
            .map(|n| format!("extern __typeof__(orig_{n}) mut_{n};"))
            .collect::<Vec<_>>()
            .join("\n");
        let hf = format!("{dir}/{tag}__eq_{}.c", f.name);
        let _ = fs::write(
            &hf,
            format!(
                "#include <stdint.h>\n#include <stdlib.h>\n#include <string.h>\n{}\n#include \"{hdr_base}\"\n{SPEC_PRELUDE}\n{typeofs}\nvoid carat_harness(void) {{\n  {}\n  {}\n  {ret}\n  __CPROVER_assert({eq}, \"carat_equiv\");\n  __CPROVER_assert(0, \"carat_reach\");\n}}\n",
                ren("orig"),
                w.decl_a.join("\n  "),
                w.decl_b.join("\n  "),
            ),
        );
        let mut files = vec![hf, orig_c.clone(), mut_c.clone()];
        files.extend(extra.iter().cloned());
        let res = cbmc_files(&files, true, &defs);
        let trap_diff = res
            .failed
            .iter()
            .any(|x| !x.contains("carat_equiv") && !x.contains("unwind") && x.contains("mut_"));
        if res.failed.iter().any(|x| x.contains("carat_equiv")) || trap_diff {
            if !undecided.is_empty() {
                obj.insert("verdict".into(), Value::String("unknown".into()));
                obj.insert(
                    "why".into(),
                    Value::String(format!(
                        "{} differs, but {} did not finish on the mutant",
                        f.name,
                        undecided.join(", ")
                    )),
                );
            } else {
                obj.insert("verdict".into(), Value::String("gap".into()));
                obj.insert("fn".into(), Value::String(f.name.clone()));
            }
            if let Some(ref h) = hit {
                obj.insert("mutated".into(), Value::String(h.clone()));
            }
            obj.insert("seconds".into(), serde_json::json!(secs()));
            return out;
        }
        if res.timed_out {
            if unknown.is_none() {
                unknown = Some(format!("{}: timed out after {}s", f.name, SPEC_TIMEOUT_MS / 1000));
            }
        } else if !res.no_body.is_empty() {
            if unknown.is_none() {
                unknown = Some(format!("{}: no body for {}", f.name, res.no_body.join(", ")));
            }
        } else if !res.reached {
            if unknown.is_none() {
                let msg = res
                    .failed
                    .first()
                    .cloned()
                    .unwrap_or_else(|| {
                        let ls: Vec<&str> = res.err.lines().filter(|l| !l.trim().is_empty()).collect();
                        ls[ls.len().saturating_sub(2)..].join(" ")
                    });
                unknown = Some(format!("{}: {msg}", f.name));
            }
        }
    }

    obj.insert(
        "verdict".into(),
        Value::String(if unknown.is_some() { "unknown" } else { "equivalent" }.into()),
    );
    if let Some(u) = unknown {
        obj.insert("why".into(), Value::String(u));
    }
    if let Some(ref h) = hit {
        obj.insert("mutated".into(), Value::String(h.clone()));
    }
    obj.insert("seconds".into(), serde_json::json!(secs()));
    out
}

/// Apply a Stage 2 result onto a spec verdict object.
/// Returns true when Stage 2 resolved the mutant and Stage 3 CBMC should be skipped.
fn apply_stage2_result(
    obj: &mut serde_json::Map<String, Value>,
    stage2: &Value,
    undecided: &[String],
    hit: Option<&str>,
    seconds: f64,
) -> bool {
    if let Some(v) = stage2.get("verdict").and_then(|v| v.as_str()) {
        if v != "unknown" {
            obj.insert("stage2".into(), Value::String(v.to_string()));
        }
    }
    if stage2.get("verdict").and_then(|v| v.as_str()) != Some("gap") {
        return false;
    }
    let fn_name = stage2.get("fn").and_then(|v| v.as_str()).unwrap_or("unknown");
    if let Some(w) = stage2.get("witness").cloned() {
        obj.insert("witness".into(), w);
    }
    if !undecided.is_empty() {
        obj.insert("verdict".into(), Value::String("unknown".into()));
        obj.insert(
            "why".into(),
            Value::String(format!(
                "{fn_name} differs, but {} did not finish on the mutant",
                undecided.join(", ")
            )),
        );
        obj.insert("stage2".into(), Value::String("diff".into()));
    } else {
        obj.insert("verdict".into(), Value::String("gap".into()));
        obj.insert("fn".into(), Value::String(fn_name.to_string()));
        obj.insert("stage2".into(), Value::String("gap".into()));
    }
    if let Some(h) = hit {
        obj.insert("mutated".into(), Value::String(h.to_string()));
    }
    obj.insert("seconds".into(), serde_json::json!(seconds));
    true
}

pub fn run_spec(batch_path: &str) -> Result<i32, String> {
    let text = fs::read_to_string(batch_path).map_err(|e| e.to_string())?;
    let batch: Vec<MutantInput> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let facts = load_facts(&default_files())?;
    let p = Program::new(facts.iter().cloned().map(facts_to_module).collect());
    // Run spec checks in parallel via rayon (preserving input order)
    let results: Vec<Value> = batch
        .par_iter()
        .map(|mu| spec_check(&p, &facts, mu))
        .collect();
    for r in results {
        println!("{}", serde_json::to_string(&r).unwrap());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage2_gap_emits_gap_when_all_claims_finished() {
        let mut obj = serde_json::Map::new();
        let stage2 = serde_json::json!({
            "verdict": "gap",
            "fn": "bytebuf_join",
            "witness": {"inputs": {"n": 2}, "orig": {"out": {}, "trap": "none"}, "mut": {"out": {}, "trap": "SIGSEGV"}, "trap_class": "SIGSEGV"},
        });
        let skipped = apply_stage2_result(&mut obj, &stage2, &[], Some("bytebuf_join"), 0.42);
        assert!(skipped);
        assert_eq!(obj.get("verdict").and_then(|v| v.as_str()), Some("gap"));
        assert_eq!(obj.get("fn").and_then(|v| v.as_str()), Some("bytebuf_join"));
        assert_eq!(obj.get("stage2").and_then(|v| v.as_str()), Some("gap"));
        assert_eq!(obj.get("mutated").and_then(|v| v.as_str()), Some("bytebuf_join"));
        assert!(obj.get("witness").is_some());
        assert!(obj.get("why").is_none());
    }

    #[test]
    fn stage2_gap_emits_unknown_and_skips_cbmc_when_claim_undecided() {
        let mut obj = serde_json::Map::new();
        let stage2 = serde_json::json!({
            "verdict": "gap",
            "fn": "histo_bytes",
            "witness": {"inputs": {"n": 8}, "orig": {"out": {}, "trap": "none"}, "mut": {"out": {}, "trap": "SIGTRAP"}, "trap_class": "SIGTRAP"},
        });
        let undecided = vec!["law_histo_digest_sensitive".to_string()];
        let skipped = apply_stage2_result(&mut obj, &stage2, &undecided, Some("count_chunk"), 0.15);
        assert!(skipped);
        assert_eq!(obj.get("verdict").and_then(|v| v.as_str()), Some("unknown"));
        assert_eq!(obj.get("stage2").and_then(|v| v.as_str()), Some("diff"));
        assert_eq!(
            obj.get("why").and_then(|v| v.as_str()),
            Some("histo_bytes differs, but law_histo_digest_sensitive did not finish on the mutant")
        );
        assert!(obj.get("witness").is_some());
        assert!(obj.get("fn").is_none());
    }

    #[test]
    fn stage2_clear_records_audit_and_continues_to_stage3() {
        let mut obj = serde_json::Map::new();
        let stage2 = serde_json::json!({"verdict": "clear"});
        let skipped = apply_stage2_result(&mut obj, &stage2, &[], Some("bytebuf_reserve"), 0.05);
        assert!(!skipped);
        assert_eq!(obj.get("stage2").and_then(|v| v.as_str()), Some("clear"));
    }

    #[test]
    fn stage2_unknown_omits_stage2_and_continues_to_stage3() {
        let mut obj = serde_json::Map::new();
        let stage2 = serde_json::json!({"verdict": "unknown", "why": "no supported public fns"});
        let skipped = apply_stage2_result(&mut obj, &stage2, &[], None, 0.01);
        assert!(!skipped);
        assert!(obj.get("stage2").is_none());
    }
}
