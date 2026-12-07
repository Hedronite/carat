use crate::config::CaratConfig;
use crate::facts::load_facts;
use crate::program::{default_files, facts_to_module, format_bound, Program, Tier, COST_KINDS};
use serde::Deserialize;
use std::fs;
use std::path::Path;

#[derive(Deserialize)]
struct LedgerEntry {
    module: String,
    grade: String,
}

fn pad_end(s: &str, w: usize) -> String {
    if s.len() >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - s.len()))
    }
}

pub fn run_bounds(fname: &str, files: &[String]) -> Result<i32, String> {
    let f_list = if files.is_empty() {
        default_files()
    } else {
        files.to_vec()
    };
    let facts = load_facts(&f_list)?;
    let mut p = Program::new(facts.into_iter().map(facts_to_module).collect());
    let f = p
        .fns
        .values()
        .find(|x| x.name == fname)
        .cloned();
    let Some(f) = f else {
        eprintln!("no function {fname}");
        return Ok(2);
    };
    let m = p.measure(&f, &[]);
    let dc = f.declared_cost();
    let row = |a: &str, d: &str, mm: &str| {
        println!("{} {} {}", pad_end(a, 13), pad_end(d, 34), mm);
    };
    println!("$ carat bounds {fname}");
    row("axis", "declared", "measured");
    let d_tier = f.ann_value("carat:concurrency:");
    let ceiling_t = d_tier.unwrap_or("tasks");
    let ceiling_tier = Tier::parse(ceiling_t).unwrap_or(Tier::Tasks);
    let ambient = if m.sinks.is_empty() {
        String::new()
    } else {
        let s: Vec<&str> = m.sinks.iter().map(|x| x.detail.as_str()).collect();
        format!("  AMBIENT: {}", s.join(", "))
    };
    row(
        "authority",
        &format!("uses [{}]", f.declared_uses().join(", ")),
        &format!("uses [{}]{ambient}", m.uses.join(", ")),
    );
    let dc_str = if dc.is_empty() {
        "unbounded (default)".to_string()
    } else {
        dc.iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mc_str = COST_KINDS
        .iter()
        .map(|&k| format!("{k} {}", format_bound(m.cost_of(k))))
        .collect::<Vec<_>>()
        .join(", ");
    row("cost", &dc_str, &mc_str);
    let tier_note = if m.tier < ceiling_tier {
        format!("        note: can tighten to {}", m.tier.as_str())
    } else {
        String::new()
    };
    row(
        "concurrency",
        &format!("{ceiling_t}{}", if d_tier.is_some() { "" } else { " (default)" }),
        &format!("{}{tier_note}", m.tier.as_str()),
    );
    row(
        "traps",
        if f.has("carat:total") { "total" } else { "may trap" },
        &format!(
            "{} guard site(s); total is graded by prove",
            format_bound(m.cost_of("guard"))
        ),
    );
    row(
        "stack",
        if f.has("carat:stack:bounded") {
            "bounded"
        } else {
            "-"
        },
        if m.bounded { "bounded" } else { "unbounded" },
    );

    let ledger_path = CaratConfig::get().ledger_path.clone();
    let ledger: Vec<LedgerEntry> = if ledger_path.exists() {
        fs::read_to_string(&ledger_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mod_floor = p
        .modules
        .iter()
        .find(|x| x.name == f.module)
        .and_then(|x| x.facts.claims.evidence_floor.clone())
        .unwrap_or_else(|| "no floor".to_string());
    let ev: Vec<&LedgerEntry> = ledger.iter().filter(|x| x.module == f.module).collect();
    let ev_str = if ev.is_empty() {
        "none".to_string()
    } else {
        let proven = ev.iter().filter(|x| x.grade == "proven").count();
        format!("{proven}/{} claims proven in {}", ev.len(), f.module)
    };
    row("evidence", &mod_floor, &ev_str);
    if !m.derivation.is_empty() {
        println!("\nderivation:");
        for s in &m.derivation {
            println!("  {} {}", pad_end(&s.kind, 8), s.detail);
        }
    }
    Ok(0)
}
