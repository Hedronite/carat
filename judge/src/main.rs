mod bounds;
mod check;
mod config;
mod datum;
mod emit_rust;
mod facts;
mod grader;
mod program;
mod prove;
mod spec_diff;

use crate::facts::load_facts;
use crate::program::{default_files, facts_to_module, Program};

fn run(cmd: &str, args: &[String], json_flag: bool) -> Result<i32, String> {
    match cmd {
        "check" => check::run_check(args, json_flag),
        "bounds" => {
            let (_opts, rest) = config::activate("bounds", args)?;
            if rest.is_empty() {
                return Err("usage: carat bounds <function> [files...]".to_string());
            }
            bounds::run_bounds(&rest[0], &rest[1..])
        }
        "datum" => {
            let (_opts, rest) = config::activate("datum", args)?;
            if rest.is_empty() {
                return Err("usage: carat datum items|hash|lock|diff [headers...]".to_string());
            }
            datum::run_datum(&rest[0], &rest[1..])
        }
        "emit-rust" => {
            let (opts, rest) = config::activate("emit-rust", args)?;
            emit_rust::run_emit_rust(&opts, &rest)
        }
        "prove" => {
            let (opts, rest) = config::activate("prove", args)?;
            let stale = opts.stale;
            let only = if !opts.only.is_empty() { opts.only } else { rest };
            let files = if !opts.files.is_empty() {
                opts.files
            } else {
                default_files()
            };
            let facts = load_facts(&files)?;
            let p = Program::new(facts.iter().cloned().map(facts_to_module).collect());
            prove::run_prove(&p, &facts, &only, stale)
        }
        "spec" => {
            let (_opts, rest) = config::activate("spec", args)?;
            if rest.is_empty() {
                return Err("usage: carat spec <batch.json>".to_string());
            }
            prove::run_spec(&rest[0])
        }
        "grade" => {
            let (opts, rest) = config::activate("grade", args)?;
            grader::run_grade(&opts, &rest)
        }
        "daemon" => {
            let (opts, rest) = config::activate("daemon", args)?;
            if !rest.is_empty() {
                return Err(
                    "usage: carat daemon [--datum-root <dir>] [--socket <unix_path>]".to_string(),
                );
            }
            grader::run_daemon(&opts)
        }
        _ => Err("usage: carat check|bounds|datum|prove|spec|emit-rust|grade|daemon".to_string()),
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() {
        eprintln!("usage: carat check|bounds|datum|prove|spec|emit-rust|grade|daemon");
        std::process::exit(2);
    }
    let cmd = raw[0].clone();
    let rest = &raw[1..];
    let json_flag = rest.iter().any(|a| a == "--json");
    let args: Vec<String> = rest.iter().filter(|a| *a != "--json").cloned().collect();

    match run(&cmd, &args, json_flag) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            if e.starts_with("usage:") {
                eprintln!("{e}");
                std::process::exit(2);
            }
            eprintln!("carat error: {e}");
            std::process::exit(1);
        }
    }
}
