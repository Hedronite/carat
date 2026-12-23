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
    pub spec_small_cap: Option<u32>,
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