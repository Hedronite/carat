use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;

static CONFIG: OnceLock<CaratConfig> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct CaratConfig {
    pub build_dir: PathBuf,
    pub ledger_path: PathBuf,
    pub lockfile_path: PathBuf,
    pub include_dirs: Vec<String>,
    pub include_dir: String,
    pub runtime_dir: String,
    pub analysis_cc: String,
    pub extractor_plugin: String,
    pub cbmc: String,
    pub zig: String,
    pub wasmtime: String,
    pub datum_root: PathBuf,
    pub spec_small_cap: Option<u32>,
}

/// Per-request isolated execution context (F5) for multi-request daemon mode.
///
/// Immutable toolchain paths are copied from `CaratConfig`, while working
/// directories, include search paths, ledger path, `small_cap`, and cache flags
/// can be overridden per request without mutating process `cwd` or calling
/// `OnceLock::set` more than once.
#[derive(Clone, Debug)]
pub struct RequestCtx {
    pub work_dir: PathBuf,
    pub facts_dir: PathBuf,
    pub spec_dir: PathBuf,
    pub include_dirs: Vec<String>,
    pub include_dir: String,
    pub runtime_dir: String,
    pub ledger_path: PathBuf,
    pub small_cap: Option<u32>,
    pub no_facts_cache: bool,
    pub analysis_cc: String,
    pub extractor_plugin: String,
    pub cbmc: String,
    pub zig: String,
    pub wasmtime: String,
    pub datum_root: PathBuf,
}

impl RequestCtx {
    pub fn from_config(cfg: &CaratConfig) -> Self {
        let no_facts_cache = env::var("CARAT_NO_FACTS_CACHE").ok().as_deref() == Some("1");
        Self {
            work_dir: cfg.build_dir.clone(),
            facts_dir: cfg.facts_dir(),
            spec_dir: cfg.spec_dir(),
            include_dirs: cfg.include_dirs.clone(),
            include_dir: cfg.include_dir.clone(),
            runtime_dir: cfg.runtime_dir.clone(),
            ledger_path: cfg.ledger_path.clone(),
            small_cap: cfg.spec_small_cap,
            no_facts_cache,
            analysis_cc: cfg.analysis_cc.clone(),
            extractor_plugin: cfg.extractor_plugin.clone(),
            cbmc: cfg.cbmc.clone(),
            zig: cfg.zig.clone(),
            wasmtime: cfg.wasmtime.clone(),
            datum_root: cfg.datum_root.clone(),
        }
    }

    pub fn include_args(&self) -> Vec<String> {
        let mut out = Vec::new();
        for d in &self.include_dirs {
            out.push("-I".to_string());
            out.push(d.clone());
        }
        out
    }

    pub fn carat_include_env(&self) -> String {
        self.include_dirs.join(":")
    }

    pub fn facts_path_for(&self, file: &str) -> PathBuf {
        let clean: String = file
            .chars()
            .map(|c| if c == '/' || c == '.' { '_' } else { c })
            .collect();
        self.facts_dir.join(format!("{clean}.facts.json"))
    }

    pub fn runtime_task_c(&self) -> String {
        format!("{}/carat_task.c", self.runtime_dir.trim_end_matches('/'))
    }

    pub fn is_dialect_header_path(&self, path: &str) -> bool {
        if path.starts_with("include/") {
            return true;
        }
        let id = self.include_dir.trim_end_matches('/');
        if id.is_empty() {
            return false;
        }
        path.starts_with(&format!("{id}/")) || path == id
    }
}

impl CaratConfig {
    pub fn get() -> &'static CaratConfig {
        CONFIG.get().expect("carat config not initialized")
    }

    pub fn init(cfg: CaratConfig) -> Result<(), String> {
        CONFIG
            .set(cfg)
            .map_err(|_| "carat config already initialized".to_string())
    }

    fn default_extractor() -> String {
        if cfg!(target_os = "macos") {
            "extractor/carat_extract.dylib".to_string()
        } else {
            "extractor/carat_extract.so".to_string()
        }
    }

    fn default_analysis_cc() -> String {
        if cfg!(target_os = "macos") {
            "/opt/homebrew/opt/llvm@23/bin/clang".to_string()
        } else {
            "clang".to_string()
        }
    }

    pub fn from_env_and_cli(opts: &ParsedOpts) -> Result<Self, String> {
        let build_dir = opts
            .build_dir
            .clone()
            .or_else(|| env::var("CARAT_BUILD_DIR").ok())
            .unwrap_or_else(|| "build".to_string());
        let ledger_path = opts
            .ledger
            .clone()
            .or_else(|| env::var("CARAT_LEDGER").ok())
            .unwrap_or_else(|| "evidence/ledger.json".to_string());
        let lockfile_path = opts
            .lockfile
            .clone()
            .or_else(|| env::var("CARAT_LOCKFILE").ok())
            .unwrap_or_else(|| "datum.lock".to_string());
        let include_dir = env::var("CARAT_INCLUDE_DIR").unwrap_or_else(|_| "include".to_string());
        let runtime_dir = env::var("CARAT_RUNTIME_DIR").unwrap_or_else(|_| "src".to_string());
        let analysis_cc =
            env::var("CARAT_ANALYSIS_CC").unwrap_or_else(|_| Self::default_analysis_cc());
        let extractor_plugin =
            env::var("CARAT_EXTRACTOR_PLUGIN").unwrap_or_else(|_| Self::default_extractor());
        let cbmc = env::var("CARAT_CBMC").unwrap_or_else(|_| "cbmc".to_string());
        let zig = env::var("CARAT_ZIG").unwrap_or_else(|_| "zig".to_string());
        let wasmtime = env::var("CARAT_WASMTIME").unwrap_or_else(|_| "wasmtime".to_string());
        let datum_root = opts
            .datum_root
            .clone()
            .or_else(|| env::var("CARAT_DATUM_ROOT").ok())
            .unwrap_or_else(|| ".".to_string());

        let spec_small_cap = match opts.small_cap {
            Some(n) => Some(n),
            None => match env::var("CARAT_SPEC_SMALL_CAP") {
                Ok(v) => {
                    let n: u32 = v
                        .parse()
                        .map_err(|_| format!("CARAT_SPEC_SMALL_CAP: '{v}' is not a positive integer"))?;
                    if n == 0 {
                        return Err("CARAT_SPEC_SMALL_CAP: must be >= 1".to_string());
                    }
                    Some(n)
                }
                Err(_) => None,
            },
        };

        let mut include_dirs = Vec::new();
        if !opts.includes.is_empty() {
            include_dirs.extend(opts.includes.clone());
        } else if let Ok(v) = env::var("CARAT_INCLUDE") {
            for part in v.split(':') {
                if !part.is_empty() {
                    include_dirs.push(part.to_string());
                }
            }
        } else {
            include_dirs.extend([
                "include".to_string(),
                "examples".to_string(),
                "tests".to_string(),
            ]);
        }
        if !include_dirs.iter().any(|d| d == &include_dir) {
            include_dirs.push(include_dir.clone());
        }

        Ok(CaratConfig {
            build_dir: PathBuf::from(build_dir),
            ledger_path: PathBuf::from(ledger_path),
            lockfile_path: PathBuf::from(lockfile_path),
            include_dirs,
            include_dir,
            runtime_dir,
            analysis_cc,
            extractor_plugin,
            cbmc,
            zig,
            wasmtime,
            datum_root: PathBuf::from(datum_root),
            spec_small_cap,
        })
    }

    pub fn include_args(&self) -> Vec<String> {
        let mut out = Vec::new();
        for d in &self.include_dirs {
            out.push("-I".to_string());
            out.push(d.clone());
        }
        out
    }

    pub fn carat_include_env(&self) -> String {
        self.include_dirs.join(":")
    }

    pub fn facts_dir(&self) -> PathBuf {
        self.build_dir.join("facts")
    }

    pub fn facts_path_for(&self, file: &str) -> PathBuf {
        let clean: String = file
            .chars()
            .map(|c| if c == '/' || c == '.' { '_' } else { c })
            .collect();
        self.facts_dir().join(format!("{clean}.facts.json"))
    }

    pub fn prove_dir(&self) -> PathBuf {
        self.build_dir.join("prove")
    }

    pub fn spec_dir(&self) -> PathBuf {
        self.build_dir.join("spec")
    }

    pub fn runtime_task_c(&self) -> String {
        format!("{}/carat_task.c", self.runtime_dir.trim_end_matches('/'))
    }
}

#[derive(Default, Debug)]
pub struct ParsedOpts {
    pub root: Option<String>,
    pub includes: Vec<String>,
    pub build_dir: Option<String>,
    pub ledger: Option<String>,
    pub lockfile: Option<String>,
    pub files: Vec<String>,
    pub only: Vec<String>,
    pub stale: bool,
    pub facts: Option<String>,
    pub out: Option<String>,
    pub small_cap: Option<u32>,
    pub datum_root: Option<String>,
    pub socket: Option<String>,
}

pub fn parse_flags(cmd: &str, args: &[String]) -> Result<(ParsedOpts, Vec<String>), String> {
    let mut opts = ParsedOpts::default();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--root" => {
                i += 1;
                opts.root = Some(take_arg(args, i)?);
            }
            "-I" | "--include" => {
                i += 1;
                opts.includes.push(take_arg(args, i)?);
            }
            "--build-dir" => {
                i += 1;
                opts.build_dir = Some(take_arg(args, i)?);
            }
            "--ledger" => {
                i += 1;
                opts.ledger = Some(take_arg(args, i)?);
            }
            "--lockfile" => {
                i += 1;
                opts.lockfile = Some(take_arg(args, i)?);
            }
            "--facts" if cmd == "emit-rust" => {
                i += 1;
                opts.facts = Some(take_arg(args, i)?);
            }
            "--out" if cmd == "emit-rust" => {
                i += 1;
                opts.out = Some(take_arg(args, i)?);
            }
            "--file" if cmd == "prove" => {
                i += 1;
                opts.files.push(take_arg(args, i)?);
            }
            "--only" if cmd == "prove" => {
                i += 1;
                opts.only.push(take_arg(args, i)?);
            }
            "--stale" if cmd == "prove" => {
                opts.stale = true;
            }
            "--small-cap" if cmd == "spec" => {
                i += 1;
                let v = take_arg(args, i)?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("--small-cap: '{v}' is not a positive integer"))?;
                if n == 0 {
                    return Err("--small-cap: must be >= 1".to_string());
                }
                opts.small_cap = Some(n);
            }
            "--datum-root" if cmd == "grade" || cmd == "daemon" => {
                i += 1;
                opts.datum_root = Some(take_arg(args, i)?);
            }
            "--socket" if cmd == "daemon" => {
                i += 1;
                opts.socket = Some(take_arg(args, i)?);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}"));
            }
            _ => {
                rest.push(args[i].clone());
            }
        }
        i += 1;
    }
    Ok((opts, rest))
}

fn take_arg(args: &[String], i: usize) -> Result<String, String> {
    args.get(i)
        .cloned()
        .ok_or_else(|| "missing flag value".to_string())
}

pub fn activate(cmd: &str, args: &[String]) -> Result<(ParsedOpts, Vec<String>), String> {
    let (opts, rest) = parse_flags(cmd, args)?;
    if let Some(ref root) = opts.root {
        env::set_current_dir(root).map_err(|e| format!("chdir --root: {e}"))?;
    } else if let Ok(root) = env::var("CARAT_ROOT") {
        if !root.is_empty() {
            env::set_current_dir(&root).map_err(|e| format!("chdir CARAT_ROOT: {e}"))?;
        }
    }
    let cfg = CaratConfig::from_env_and_cli(&opts)?;
    CaratConfig::init(cfg)?;
    Ok((opts, rest))
}

pub fn is_dialect_header_path(path: &str) -> bool {
    let Some(cfg) = CONFIG.get() else {
        return path.starts_with("include/");
    };
    if path.starts_with("include/") {
        return true;
    }
    let id = cfg.include_dir.trim_end_matches('/');
    if id.is_empty() {
        return false;
    }
    path.starts_with(&format!("{id}/")) || path == id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_flags_accepts_grade_and_daemon_flags() {
        let g_args = vec![
            "--datum-root".to_string(),
            "/tmp/root".to_string(),
            "req.json".to_string(),
        ];
        let (opts, rest) = parse_flags("grade", &g_args).unwrap();
        assert_eq!(opts.datum_root.as_deref(), Some("/tmp/root"));
        assert_eq!(rest, vec!["req.json"]);

        let d_args = vec![
            "--datum-root".to_string(),
            "/tmp/root".to_string(),
            "--socket".to_string(),
            "/tmp/g.sock".to_string(),
        ];
        let (dopts, drest) = parse_flags("daemon", &d_args).unwrap();
        assert_eq!(dopts.datum_root.as_deref(), Some("/tmp/root"));
        assert_eq!(dopts.socket.as_deref(), Some("/tmp/g.sock"));
        assert!(drest.is_empty());

        assert!(parse_flags("grade", &["--socket".to_string(), "/tmp/g.sock".to_string()]).is_err());
        assert!(parse_flags("check", &["--datum-root".to_string(), "/tmp".to_string()]).is_err());
    }

    #[test]
    fn request_ctx_from_config_copies_fields_and_isolates_overrides() {
        let cfg = CaratConfig {
            build_dir: PathBuf::from("build"),
            ledger_path: PathBuf::from("evidence/ledger.json"),
            lockfile_path: PathBuf::from("datum.lock"),
            include_dirs: vec!["include".to_string(), "examples".to_string()],
            include_dir: "include".to_string(),
            runtime_dir: "src".to_string(),
            analysis_cc: "clang".to_string(),
            extractor_plugin: "carat_extract.so".to_string(),
            cbmc: "cbmc".to_string(),
            zig: "zig".to_string(),
            wasmtime: "wasmtime".to_string(),
            datum_root: PathBuf::from("."),
            spec_small_cap: Some(8),
        };
        let mut ctx = RequestCtx::from_config(&cfg);
        assert_eq!(ctx.work_dir, PathBuf::from("build"));
        assert_eq!(ctx.facts_dir, PathBuf::from("build/facts"));
        assert_eq!(ctx.spec_dir, PathBuf::from("build/spec"));
        assert_eq!(ctx.small_cap, Some(8));
        assert_eq!(ctx.zig, "zig");
        assert_eq!(ctx.wasmtime, "wasmtime");
        assert_eq!(ctx.datum_root, PathBuf::from("."));
        assert!(ctx.is_dialect_header_path("include/carat.h"));
        assert!(!ctx.is_dialect_header_path("examples/ratelimit.h"));

        // Overriding per-request fields does not affect cfg.
        ctx.work_dir = PathBuf::from("/tmp/req1");
        ctx.facts_dir = PathBuf::from("/tmp/req1/facts");
        ctx.spec_dir = PathBuf::from("/tmp/req1/spec");
        ctx.include_dir = "/tmp/rt/include".to_string();
        ctx.no_facts_cache = true;
        ctx.small_cap = Some(4);
        assert!(ctx.is_dialect_header_path("/tmp/rt/include/carat.h"));
        assert_eq!(ctx.runtime_task_c(), "src/carat_task.c");
        assert_eq!(cfg.build_dir, PathBuf::from("build"));
        assert_eq!(cfg.spec_small_cap, Some(8));
    }
}
