mod bounds;
mod check;
mod datum;
mod facts;
mod program;
mod prove;

use crate::facts::load_facts;
use crate::program::{default_files, facts_to_module, Program};

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() {
        eprintln!("usage: carat check|bounds|datum|prove|spec");
        std::process::exit(2);
    }
    let cmd = raw[0].as_str();
    let rest = &raw[1..];
    let json_flag = rest.iter().any(|a| a == "--json");
    let args: Vec<String> = rest.iter().filter(|a| *a != "--json").cloned().collect();

    let res = match cmd {
        "check" => check::run_check(&args, json_flag),
        "bounds" => {
            if args.is_empty() {
                eprintln!("usage: carat bounds <function> [files...]");
                std::process::exit(2);
            }
            bounds::run_bounds(&args[0], &args[1..])
        }
        "datum" => {
            if args.is_empty() {
                eprintln!("usage: carat datum items|hash|lock|diff [headers...]");
                std::process::exit(2);
            }
            datum::run_datum(&args[0], &args[1..])
        }
        "prove" => {
            let stale = args.iter().any(|a| a == "--stale");
            let only: Vec<String> = args.iter().filter(|a| *a != "--stale").cloned().collect();
            let files = default_files();
            match load_facts(&files) {
                Ok(facts) => {
                    let p = Program::new(facts.iter().cloned().map(facts_to_module).collect());
                    prove::run_prove(&p, &facts, &only, stale)
                }
                Err(e) => Err(e),
            }
        }
        "spec" => {
            if args.is_empty() {
                eprintln!("usage: carat spec <batch.json>");
                std::process::exit(2);
            }
            prove::run_spec(&args[0])
        }
        _ => {
            eprintln!("usage: carat check|bounds|datum|prove|spec");
            std::process::exit(2);
        }
    };

    match res {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("carat error: {e}");
            std::process::exit(1);
        }
    }
}
