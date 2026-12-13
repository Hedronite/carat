//! `carat emit-rust`: fail-closed, deterministic Rust bindings from `carat.facts/1`.
//!
//! The emitter only reads the facts document's declared surface. It never reads
//! `TypeRef.canonical`, `toolchain.*`, paths other than `datum.header`,
//! timestamps, or ledger timings, so its output is byte-identical across hosts
//! for the fixed-width, pointer-free datums Carat allows.

use crate::config::CaratConfig;
use crate::facts::{EnumFact, FactsDoc, FieldFact, FnFact, RecordFact, TypeRef};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::Path;

pub const STALE_FACTS: &str = "stale facts missing M1.5 fields (pointee_const/offset_bytes); re-extract";

const USAGE: &str = "usage: carat emit-rust [--facts <path.facts.json>] [--lockfile <datum.lock>] [--ledger <ledger.json>] [--out <file.rs>] [file.c|file.h]";

// ---------------------------------------------------------------------------
// CLI entry point
// ---------------------------------------------------------------------------

pub fn run_emit_rust(opts: &crate::config::ParsedOpts, rest: &[String]) -> Result<i32, String> {
    let facts = match &opts.facts {
        Some(path) => {
            let text = fs::read_to_string(path).map_err(|e| format!("read facts {path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("parse facts {path}: {e}"))?
        }
        None => {
            let files: Vec<&String> = rest.iter().filter(|a| !a.starts_with('-')).collect();
            let file = match files.as_slice() {
                [] => return Err(USAGE.to_string()),
                [f] => (*f).clone(),
                _ => return Err(format!("emit-rust: expected one input file\n{USAGE}")),
            };
            if !file.ends_with(".c") && !file.ends_with(".h") {
                return Err(format!("emit-rust: expected a .c or .h file, got '{file}'"));
            }
            crate::facts::extract_one(&file, file.ends_with(".h"))?
        }
    };

    if opts.ledger.is_some() {
        check_ledger(&facts)?;
    }

    let text = emit(&facts)?;
    match &opts.out {
        Some(out) => {
            if let Some(parent) = Path::new(out).parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create {}: {e}", parent.display()))?;
                }
            }
            fs::write(out, text.as_bytes()).map_err(|e| format!("write {out}: {e}"))?;
        }
        None => print!("{text}"),
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Fail-closed gates
// ---------------------------------------------------------------------------

fn all_type_refs(facts: &FactsDoc) -> Vec<&TypeRef> {
    let mut out = Vec::new();
    for f in &facts.functions {
        out.push(&f.return_type);
        for p in &f.params {
            out.push(&p.ty);
        }
    }
    for d in &facts.declarations {
        out.push(&d.return_type);
        out.extend(d.params.iter());
    }
    for r in &facts.records {
        for f in &r.fields {
            out.push(&f.ty);
            if let Some(el) = &f.element_type {
                out.push(el);
            }
        }
    }
    for e in &facts.enums {
        out.push(&e.underlying_type);
    }
    out
}

pub fn ensure_not_stale(facts: &FactsDoc) -> Result<(), String> {
    if all_type_refs(facts).into_iter().any(|t| t.pointee_const.is_none()) {
        return Err(STALE_FACTS.to_string());
    }
    if facts
        .records
        .iter()
        .flat_map(|r| r.fields.iter())
        .any(|f| f.offset_bytes.is_none())
    {
        return Err(STALE_FACTS.to_string());
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct LedgerEntry {
    module: String,
    claim: String,
    grade: String,
    datum: Option<String>,
    habit: Option<String>,
}

/// Verify every claim `carat check` would expect for this module is `proven`
/// and fresh against `(datum.hash, habit_hash)`.
pub fn verify_ledger(facts: &FactsDoc, text: &str, label: &str) -> Result<(), String> {
    let mut expected: Vec<String> = Vec::new();
    for law in &facts.claims.laws {
        expected.push(law.name.clone());
    }
    for inv in &facts.claims.invariants {
        expected.push(format!("{inv}:establish"));
        expected.push(format!("{inv}:preserve"));
    }
    expected.extend(facts.claims.totals.iter().cloned());
    if expected.is_empty() {
        return Ok(());
    }

    let entries: Vec<LedgerEntry> =
        serde_json::from_str(text).map_err(|e| format!("parse ledger {label}: {e}"))?;
    let datum = facts
        .datum
        .hash
        .as_deref()
        .ok_or_else(|| format!("facts for module '{}' have no datum hash", facts.module))?;
    let habit = facts.habit_hash.as_str();

    for claim in expected {
        let Some(entry) = entries
            .iter()
            .find(|x| x.module == facts.module && x.claim == claim)
        else {
            return Err(format!(
                "ledger {label}: module '{}' has no claim '{claim}'; run `carat prove` before emitting",
                facts.module
            ));
        };
        if entry.grade != "proven" {
            return Err(format!(
                "ledger {label}: module '{}' claim '{claim}' is '{}', not proven",
                facts.module, entry.grade
            ));
        }
        if entry.datum.as_deref() != Some(datum) {
            return Err(format!(
                "ledger {label}: module '{}' claim '{claim}' is stale (datum {} != {datum}); re-prove",
                facts.module,
                entry.datum.as_deref().unwrap_or("null")
            ));
        }
        if entry.habit.as_deref() != Some(habit) {
            return Err(format!(
                "ledger {label}: module '{}' claim '{claim}' is stale (habit {} != {habit}); re-prove",
                facts.module,
                entry.habit.as_deref().unwrap_or("null")
            ));
        }
    }
    Ok(())
}

pub fn check_ledger(facts: &FactsDoc) -> Result<(), String> {
    let cfg = CaratConfig::get();
    let text = fs::read_to_string(&cfg.ledger_path)
        .map_err(|e| format!("read ledger {}: {e}", cfg.ledger_path.display()))?;
    verify_ledger(facts, &text, &cfg.ledger_path.display().to_string())
}

// ---------------------------------------------------------------------------
// Codegen
// ---------------------------------------------------------------------------

struct Names {
    records: HashMap<String, String>,
    enums: HashMap<String, String>,
    aliases: Vec<String>,
    alias_targets: BTreeMap<String, String>,
}

impl Names {
    fn record(&self, id: &str) -> Result<String, String> {
        self.records
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unresolved record id {id}; is CARAT_INCLUDE_DIR set?"))
    }

    fn enumeration(&self, id: &str) -> Result<String, String> {
        self.enums
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unresolved enum id {id}; is CARAT_INCLUDE_DIR set?"))
    }
}

pub fn emit(facts: &FactsDoc) -> Result<String, String> {
    let cfg = CaratConfig::get();
    let label = cfg.lockfile_path.display().to_string();
    let lock_text = fs::read_to_string(&cfg.lockfile_path)
        .map_err(|e| format!("read lockfile {label}: {e}"))?;
    let lock: HashMap<String, BTreeMap<String, String>> =
        serde_json::from_str(&lock_text).map_err(|e| format!("parse lockfile {label}: {e}"))?;
    emit_with_lock(facts, &lock, &label)
}

pub fn emit_with_lock(
    facts: &FactsDoc,
    lock: &HashMap<String, BTreeMap<String, String>>,
    label: &str,
) -> Result<String, String> {
    ensure_not_stale(facts)?;

    let header = facts
        .datum
        .header
        .clone()
        .ok_or_else(|| format!("module '{}' has no datum header; nothing to emit", facts.module))?;
    let datum_hash = facts
        .datum
        .hash
        .clone()
        .ok_or_else(|| format!("facts for {header} have no datum hash"))?;

    crate::datum::verify_lock(facts, lock, label)?;

    let exported = exported_functions(facts, &header)?;
    let tokens = collect_tokens(facts, &header, &exported);
    let (records, enums, names) = type_closure(facts, &header, &exported, &tokens)?;

    let mut blocks: Vec<String> = Vec::new();

    blocks.push(format!(
        "#[allow(non_camel_case_types, dead_code)]\npub const MODULE: &str = \"{}\";",
        escape(&facts.module)
    ));
    blocks.push(format!(
        "#[allow(non_camel_case_types, dead_code)]\npub const DATUM_HEADER: &str = \"{}\";",
        escape(&header)
    ));
    blocks.push(format!(
        "#[allow(non_camel_case_types, dead_code)]\npub const DATUM_HASH: &str = \"{}\";",
        escape(&datum_hash)
    ));
    blocks.push(format!(
        "#[allow(non_camel_case_types, dead_code)]\npub const HABIT_HASH: &str = \"{}\";",
        escape(&facts.habit_hash)
    ));
    blocks.push(format!(
        "#[allow(non_camel_case_types, dead_code)]\npub const EVIDENCE_FLOOR: Option<&str> = {};",
        match &facts.claims.evidence_floor {
            Some(f) => format!("Some(\"{}\")", escape(f)),
            None => "None".to_string(),
        }
    ));
    blocks.push(
        "#[allow(dead_code)]\npub const fn assert_datum_hash(expected: &str) {\n    \
         let a = DATUM_HASH.as_bytes();\n    \
         let b = expected.as_bytes();\n    \
         if a.len() != b.len() {\n        \
         panic!(\"carat datum hash length mismatch\");\n    \
         }\n    \
         let mut i = 0;\n    \
         while i < a.len() {\n        \
         if a[i] != b[i] {\n            \
         panic!(\"carat datum hash mismatch\");\n        \
         }\n        \
         i += 1;\n    \
         }\n}"
            .to_string(),
    );

    for constant in integer_constants(facts, &header)? {
        blocks.push(constant);
    }
    for alias in &names.aliases {
        let target = names
            .alias_targets
            .get(alias)
            .cloned()
            .ok_or_else(|| format!("internal: alias {alias} without target"))?;
        blocks.push(format!(
            "#[allow(non_camel_case_types, dead_code)]\npub type {alias} = {target};"
        ));
    }
    for r in &records {
        blocks.push(emit_record(r, &names)?);
    }
    for e in &enums {
        blocks.push(emit_enum(e, &names)?);
    }
    for r in &records {
        blocks.push(layout_assertion(r, &names)?);
    }
    blocks.push(emit_raw(&exported, &names)?);
    for f in &exported {
        if let Some(wrapper) = emit_wrapper(f, &names)? {
            blocks.push(wrapper);
        }
    }

    Ok(format!("{}\n", blocks.join("\n\n")))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

// ---- exported functions ---------------------------------------------------

fn exported_functions<'a>(facts: &'a FactsDoc, header: &str) -> Result<Vec<&'a FnFact>, String> {
    let declared: BTreeSet<&str> = facts
        .declarations
        .iter()
        .filter(|d| d.file == header && d.linkage == "external")
        .map(|d| d.name.as_str())
        .collect();

    let mut out: Vec<&FnFact> = Vec::new();
    for f in &facts.functions {
        if !declared.contains(f.name.as_str()) || f.linkage != "external" {
            continue;
        }
        if f.annotations.iter().any(|a| {
            a.starts_with("carat:law:") || a == "carat:invariant" || a == "carat:generator"
        }) {
            continue;
        }
        out.push(f);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

fn collect_tokens(facts: &FactsDoc, header: &str, exported: &[&FnFact]) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    let mut push = |w: &str| {
        let mut cur = String::new();
        for c in w.chars() {
            if c.is_alphanumeric() || c == '_' {
                cur.push(c);
            } else if !cur.is_empty() {
                tokens.insert(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            tokens.insert(cur);
        }
    };
    for f in exported {
        push(&f.return_type.written);
        for p in &f.params {
            push(&p.ty.written);
        }
    }
    for r in &facts.records {
        if r.decl_file != header {
            continue;
        }
        for f in &r.fields {
            push(&f.ty.written);
            if let Some(el) = &f.element_type {
                push(&el.written);
            }
        }
    }
    for e in &facts.enums {
        if e.decl_file != header {
            continue;
        }
        for v in &e.variants {
            push(&v.name);
        }
    }
    tokens
}

// ---- type closure ---------------------------------------------------------

fn primary_name(
    name: &Option<String>,
    typedefs: &[String],
    tokens: &BTreeSet<String>,
    what: &str,
) -> Result<String, String> {
    if let Some(n) = name {
        if !n.trim().is_empty() {
            return Ok(n.clone());
        }
    }
    if typedefs.is_empty() {
        return Err(format!(
            "unnamed {what} has no typedef_names; give it a name in the datum"
        ));
    }
    if typedefs.len() == 1 {
        return Ok(typedefs[0].clone());
    }
    let mut used: Vec<&String> = typedefs.iter().filter(|t| tokens.contains(*t)).collect();
    used.sort();
    if let Some(n) = used.first() {
        return Ok((*n).clone());
    }
    let mut sorted = typedefs.to_vec();
    sorted.sort();
    Ok(sorted[0].clone())
}

fn type_closure(
    facts: &FactsDoc,
    header: &str,
    exported: &[&FnFact],
    tokens: &BTreeSet<String>,
) -> Result<(Vec<RecordFact>, Vec<EnumFact>, Names), String> {
    let rec_by_id: HashMap<&str, &RecordFact> =
        facts.records.iter().map(|r| (r.id.as_str(), r)).collect();
    let enum_by_id: HashMap<&str, &EnumFact> =
        facts.enums.iter().map(|e| (e.id.as_str(), e)).collect();

    let mut rec_q: VecDeque<String> = VecDeque::new();
    let mut enum_q: VecDeque<String> = VecDeque::new();
    let mut seen_rec: BTreeSet<String> = BTreeSet::new();
    let mut seen_enum: BTreeSet<String> = BTreeSet::new();

    for r in &facts.records {
        if r.decl_file == header && seen_rec.insert(r.id.clone()) {
            rec_q.push_back(r.id.clone());
        }
    }
    for e in &facts.enums {
        if e.decl_file == header && seen_enum.insert(e.id.clone()) {
            enum_q.push_back(e.id.clone());
        }
    }
    for f in exported {
        enqueue_type(&f.return_type, "", &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
        for p in &f.params {
            enqueue_type(&p.ty, &p.name, &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
        }
    }

    let mut records: Vec<RecordFact> = Vec::new();
    let mut enums: Vec<EnumFact> = Vec::new();

    while let Some(id) = rec_q.pop_front() {
        let Some(r) = rec_by_id.get(id.as_str()) else {
            return Err(format!(
                "unresolved record id {id} referenced in {header}; is CARAT_INCLUDE_DIR set?"
            ));
        };
        if r.tag == "union" {
            return Err(format!(
                "union records are not supported (record '{}'); use a struct in the datum",
                display_name(r)
            ));
        }
        for f in &r.fields {
            enqueue_type(&f.ty, &f.name, &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
            if let Some(el) = &f.element_type {
                enqueue_type(el, &f.name, &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
            }
        }
        records.push((*r).clone());
    }

    while let Some(id) = enum_q.pop_front() {
        let Some(e) = enum_by_id.get(id.as_str()) else {
            return Err(format!(
                "unresolved enum id {id} referenced in {header}; is CARAT_INCLUDE_DIR set?"
            ));
        };
        if let Some(rid) = &e.underlying_type.record_id {
            if seen_rec.insert(rid.clone()) {
                rec_q.push_back(rid.clone());
            }
        }
        enums.push((*e).clone());
    }
    // The enum loop may have added records; drain them.
    while let Some(id) = rec_q.pop_front() {
        let Some(r) = rec_by_id.get(id.as_str()) else {
            return Err(format!(
                "unresolved record id {id} referenced in {header}; is CARAT_INCLUDE_DIR set?"
            ));
        };
        if r.tag == "union" {
            return Err(format!(
                "union records are not supported (record '{}'); use a struct in the datum",
                display_name(r)
            ));
        }
        for f in &r.fields {
            enqueue_type(&f.ty, &f.name, &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
            if let Some(el) = &f.element_type {
                enqueue_type(el, &f.name, &mut rec_q, &mut enum_q, &mut seen_rec, &mut seen_enum);
            }
        }
        records.push((*r).clone());
    }

    let mut rec_names: Vec<(String, RecordFact)> = Vec::new();
    for r in records {
        let typedefs = r.typedef_names.clone().unwrap_or_default();
        let primary = primary_name(&r.name, &typedefs, tokens, "record")?;
        rec_names.push((primary, r));
    }
    let mut enum_names: Vec<(String, EnumFact)> = Vec::new();
    for e in enums {
        let primary = primary_name(&e.name, &e.typedef_names, tokens, "enum")?;
        enum_names.push((primary, e));
    }

    rec_names.sort_by(|a, b| a.0.cmp(&b.0));
    enum_names.sort_by(|a, b| a.0.cmp(&b.0));

    let mut names = Names {
        records: HashMap::new(),
        enums: HashMap::new(),
        aliases: Vec::new(),
        alias_targets: BTreeMap::new(),
    };
    for (primary, r) in &rec_names {
        names.records.insert(r.id.clone(), primary.clone());
    }
    for (primary, e) in &enum_names {
        names.enums.insert(e.id.clone(), primary.clone());
    }
    for (primary, r) in &rec_names {
        let typedefs = r.typedef_names.clone().unwrap_or_default();
        for alias in &typedefs {
            if alias != primary && tokens.contains(alias) {
                names
                    .alias_targets
                    .insert(alias.clone(), primary.clone());
            }
        }
    }
    for (primary, e) in &enum_names {
        for alias in &e.typedef_names {
            if alias != primary && tokens.contains(alias) {
                names
                    .alias_targets
                    .insert(alias.clone(), primary.clone());
            }
        }
    }
    names.aliases = names.alias_targets.keys().cloned().collect();

    Ok((
        rec_names.into_iter().map(|(_, r)| r).collect(),
        enum_names.into_iter().map(|(_, e)| e).collect(),
        names,
    ))
}

fn enqueue_type(
    t: &TypeRef,
    field: &str,
    rec_q: &mut VecDeque<String>,
    enum_q: &mut VecDeque<String>,
    seen_rec: &mut BTreeSet<String>,
    seen_enum: &mut BTreeSet<String>,
) {
    let _ = field;
    if let Some(id) = &t.record_id {
        if seen_rec.insert(id.clone()) {
            rec_q.push_back(id.clone());
        }
    }
    if let Some(id) = &t.enum_id {
        if seen_enum.insert(id.clone()) {
            enum_q.push_back(id.clone());
        }
    }
}

fn display_name(r: &RecordFact) -> String {
    r.name
        .clone()
        .or_else(|| r.typedef_names.as_ref().and_then(|v| v.first().cloned()))
        .unwrap_or_else(|| r.id.clone())
}

// ---- primitive + type mapping --------------------------------------------

fn strip_const(s: &str) -> String {
    let mut parts: Vec<&str> = s.split_whitespace().collect();
    while parts.first() == Some(&"const") {
        parts.remove(0);
    }
    while parts.last() == Some(&"const") {
        parts.pop();
    }
    parts.join(" ")
}

fn base_rust(w: &str, ctx: &str) -> Result<String, String> {
    let name = match w {
        "bool" | "_Bool" => "bool",
        "uint8_t" | "unsigned char" => "u8",
        "int8_t" | "signed char" => "i8",
        "uint16_t" | "unsigned short" => "u16",
        "int16_t" | "short" => "i16",
        "uint32_t" | "unsigned int" => "u32",
        "int32_t" | "int" => "i32",
        "uint64_t" => "u64",
        "int64_t" => "i64",
        "size_t" | "uintptr_t" => "usize",
        "ptrdiff_t" | "ssize_t" | "intptr_t" => "isize",
        "float" => "f32",
        "double" => "f64",
        "char" => "core::ffi::c_char",
        other => {
            return Err(format!(
                "unmapped C type '{other}' in {ctx}; extend emit-rust's primitive map"
            ))
        }
    };
    Ok(name.to_string())
}

fn pointer_type(t: &TypeRef, names: &Names, ctx: &str) -> Result<String, String> {
    let w = t.written.trim();
    if w.contains("(*") {
        return Err(format!(
            "function-pointer type '{w}' in {ctx} is not supported; expose a plain C function"
        ));
    }
    if w.matches('*').count() > 1 {
        return Err(format!(
            "double pointer type '{w}' in {ctx} is not supported; take one level of indirection"
        ));
    }
    if t.is_volatile || w.split_whitespace().any(|p| p == "volatile") {
        return Err(format!(
            "volatile type '{w}' in {ctx} is not supported in a datum"
        ));
    }
    let pointee_w = strip_const(w.trim_end_matches('*').trim());
    if pointee_w == "void" {
        return Err(format!(
            "void pointer type '{w}' in {ctx} has no Rust pointee; use a typed pointer"
        ));
    }
    let pointee = if let Some(rid) = &t.record_id {
        names.record(rid).map_err(|e| format!("{e} (in {ctx})"))?
    } else if let Some(eid) = &t.enum_id {
        names.enumeration(eid).map_err(|e| format!("{e} (in {ctx})"))?
    } else {
        base_rust(&pointee_w, ctx)?
    };
    let is_const = t.pointee_const.unwrap_or(false) || w.starts_with("const ");
    Ok(format!("{} {pointee}", if is_const { "*const" } else { "*mut" }))
}

fn value_type(t: &TypeRef, names: &Names, ctx: &str) -> Result<String, String> {
    if t.is_pointer || t.written.contains('*') {
        return pointer_type(t, names, ctx);
    }
    if t.is_volatile || t.written.split_whitespace().any(|p| p == "volatile") {
        return Err(format!(
            "volatile type '{}' in {ctx} is not supported in a datum",
            t.written
        ));
    }
    if let Some(rid) = &t.record_id {
        return names.record(rid).map_err(|e| format!("{e} (in {ctx})"));
    }
    if let Some(eid) = &t.enum_id {
        return names.enumeration(eid).map_err(|e| format!("{e} (in {ctx})"));
    }
    base_rust(&strip_const(t.written.trim()), ctx)
}

fn field_type(f: &FieldFact, names: &Names, ctx: &str) -> Result<String, String> {
    match &f.array_len {
        Some(len) => {
            let n: u64 = len
                .trim()
                .parse()
                .map_err(|_| format!("array length '{len}' for {ctx} is not a decimal literal"))?;
            let elem = f.element_type.as_ref().ok_or_else(|| {
                format!("{STALE_FACTS} ({ctx} has array_len but no element_type)")
            })?;
            let elem_ty = value_type(elem, names, ctx)?;
            Ok(format!("[{elem_ty}; {n}]"))
        }
        None => value_type(&f.ty, names, ctx),
    }
}

// ---- integer #define constants -------------------------------------------

fn integer_constants(facts: &FactsDoc, header: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for m in &facts.macros {
        if m.file != header || m.is_function_like || m.variadic {
            continue;
        }
        if let Some(decl) = parse_integer_macro(&m.name, &m.body) {
            out.push(decl);
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out.into_iter().map(|(_, s)| s).collect())
}

fn parse_integer_macro(name: &str, body: &str) -> Option<(String, String)> {
    let mut s = body.trim();
    if s.starts_with('(') && s.ends_with(')') {
        s = s[1..s.len() - 1].trim();
    }
    if s.is_empty() || !s.is_ascii() {
        return None;
    }
    let mut end = s.len();
    while end > 0 && matches!(s.as_bytes()[end - 1], b'u' | b'U' | b'l' | b'L') {
        end -= 1;
    }
    let (digits, suffix) = s.split_at(end);
    if digits.is_empty() {
        return None;
    }
    if suffix.matches(['l', 'L']).count() > 2 {
        return None;
    }
    let unsigned = suffix.bytes().any(|b| b == b'u' || b == b'U');
    let long = suffix.bytes().any(|b| b == b'l' || b == b'L');
    let value = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()?
    } else if digits.bytes().all(|b| b.is_ascii_digit()) {
        digits.parse::<u64>().ok()?
    } else {
        return None;
    };
    let (ty, text) = match (unsigned, long) {
        (false, false) if value <= i32::MAX as u64 => ("i32", value.to_string()),
        (false, false) => ("i64", value.to_string()),
        (false, true) => ("i64", value.to_string()),
        (true, false) if value <= u32::MAX as u64 => ("u32", value.to_string()),
        (true, _) => ("u64", value.to_string()),
    };
    let ident = rust_ident(name);
    Some((
        name.to_string(),
        format!("#[allow(non_camel_case_types, dead_code)]\npub const {ident}: {ty} = {text};"),
    ))
}

// ---- records --------------------------------------------------------------

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
    "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final",
    "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "union",
];

fn rust_ident(name: &str) -> String {
    if name.is_empty() {
        return "field_".to_string();
    }
    if KEYWORDS.contains(&name) {
        return match name {
            "self" | "Self" | "super" | "crate" => format!("field_{name}"),
            _ => format!("r#{name}"),
        };
    }
    name.to_string()
}

fn emit_record(r: &RecordFact, names: &Names) -> Result<String, String> {
    let primary = names
        .records
        .get(&r.id)
        .cloned()
        .ok_or_else(|| format!("internal: record {} has no name", r.id))?;

    let mut seen_offsets: BTreeMap<u64, &str> = BTreeMap::new();
    for f in &r.fields {
        if let Some(off) = f.offset_bytes {
            if let Some(prev) = seen_offsets.insert(off, f.name.as_str()) {
                return Err(format!(
                    "record '{primary}' has overlapping field offsets at byte {off} ('{prev}' and '{}'); bitfields are not supported",
                    f.name
                ));
            }
        }
        if f.name.is_empty() {
            return Err(format!("record '{primary}' has an unnamed field; name it in the datum"));
        }
    }

    let any_private = r.fields.iter().any(|f| f.is_private);
    let has_wide_array = r
        .fields
        .iter()
        .any(|f| f.array_len.as_deref().and_then(|l| l.trim().parse::<u64>().ok()).map(|n| n > 32).unwrap_or(false));
    let derive_default = !any_private && !has_wide_array;

    let repr = if r.align_bytes >= 2 && r.align_bytes.is_power_of_two() {
        format!("#[repr(C, align({}))]", r.align_bytes)
    } else {
        "#[repr(C)]".to_string()
    };
    let mut derives = "Clone, Copy, Debug, PartialEq, Eq".to_string();
    if derive_default {
        derives.push_str(", Default");
    }

    let mut out = String::new();
    out.push_str("#[allow(non_camel_case_types, dead_code)]\n");
    out.push_str(&repr);
    out.push('\n');
    out.push_str(&format!("#[derive({derives})]\n"));
    out.push_str(&format!("pub struct {primary} {{\n"));
    for f in &r.fields {
        let ident = rust_ident(&f.name);
        let ty = field_type(f, names, &format!("field '{}.{}'", primary, f.name))?;
        if f.is_private {
            out.push_str(&format!("    {ident}: {ty},\n"));
        } else {
            out.push_str(&format!("    pub {ident}: {ty},\n"));
        }
    }
    out.push_str("}\n");

    if any_private {
        out.push_str(&format!(
            "\n#[allow(non_camel_case_types, dead_code)]\nimpl {primary} {{\n    pub const fn zeroed() -> Self {{\n        unsafe {{ core::mem::zeroed() }}\n    }}\n}}\n"
        ));
    }
    Ok(out.trim_end().to_string())
}

fn layout_assertion(r: &RecordFact, names: &Names) -> Result<String, String> {
    let primary = names
        .records
        .get(&r.id)
        .cloned()
        .ok_or_else(|| format!("internal: record {} has no name", r.id))?;
    let mut out = String::new();
    out.push_str("#[allow(non_camel_case_types, dead_code)]\nconst _: () = {\n");
    out.push_str(&format!(
        "    assert!(core::mem::size_of::<{primary}>() == {});\n",
        r.size_bytes
    ));
    out.push_str(&format!(
        "    assert!(core::mem::align_of::<{primary}>() == {});\n",
        r.align_bytes
    ));
    for f in &r.fields {
        let off = f
            .offset_bytes
            .ok_or_else(|| STALE_FACTS.to_string())?;
        out.push_str(&format!(
            "    assert!(core::mem::offset_of!({primary}, {}) == {off});\n",
            rust_ident(&f.name)
        ));
    }
    out.push_str("};");
    Ok(out)
}

// ---- enums ----------------------------------------------------------------

fn enum_repr(e: &EnumFact) -> Result<&'static str, String> {
    let signed = e.is_signed;
    match (e.size_bytes, signed) {
        (1, false) => Ok("u8"),
        (1, true) => Ok("i8"),
        (2, false) => Ok("u16"),
        (2, true) => Ok("i16"),
        (4, false) => Ok("u32"),
        (4, true) => Ok("i32"),
        (8, false) => Ok("u64"),
        (8, true) => Ok("i64"),
        (n, _) => Err(format!(
            "enum size {n} bytes is not a supported scalar width (1, 2, 4, or 8)"
        )),
    }
}

fn emit_enum(e: &EnumFact, names: &Names) -> Result<String, String> {
    let primary = names
        .enums
        .get(&e.id)
        .cloned()
        .ok_or_else(|| format!("internal: enum {} has no name", e.id))?;
    let repr = enum_repr(e)?;
    let mut out = String::new();
    out.push_str("#[allow(non_camel_case_types, dead_code)]\n");
    out.push_str("#[repr(transparent)]\n");
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n");
    out.push_str(&format!("pub struct {primary}(pub {repr});\n"));
    let mut variants: Vec<&crate::facts::EnumVariantFact> = e.variants.iter().collect();
    variants.sort_by(|a, b| a.value.cmp(&b.value).then_with(|| a.name.cmp(&b.name)));
    if !variants.is_empty() {
        out.push_str(&format!(
            "\n#[allow(non_camel_case_types, dead_code)]\nimpl {primary} {{\n"
        ));
        for v in variants {
            out.push_str(&format!(
                "    pub const {}: Self = Self({});\n",
                rust_ident(&v.name),
                v.value
            ));
        }
        out.push_str("}\n");
    }
    Ok(out.trim_end().to_string())
}

// ---- functions ------------------------------------------------------------

fn param_ident(name: &str, i: usize) -> String {
    if name.is_empty() {
        format!("arg{i}")
    } else {
        rust_ident(name)
    }
}

fn raw_param(f: &FnFact, i: usize, names: &Names) -> Result<String, String> {
    let p = &f.params[i];
    let ident = param_ident(&p.name, i);
    let ctx = format!("parameter '{ident}' of '{}'", f.name);
    if p.array_len.is_some() {
        return Err(format!(
            "array-typed parameter '{ident}' of '{}' is not supported; pass a pointer and a length",
            f.name
        ));
    }
    if p.ty.written.contains("...") {
        return Err(format!("variadic function '{}' is not supported", f.name));
    }
    let ty = value_type(&p.ty, names, &ctx)?;
    Ok(format!("{ident}: {ty}"))
}

fn raw_return(f: &FnFact, names: &Names) -> Result<String, String> {
    if !f.return_type.is_pointer && f.return_type.written.trim() == "void" {
        return Ok(String::new());
    }
    let ty = value_type(&f.return_type, names, &format!("return of '{}'", f.name))?;
    Ok(format!(" -> {ty}"))
}

fn emit_raw(exported: &[&FnFact], names: &Names) -> Result<String, String> {
    let mut out = String::new();
    out.push_str("#[allow(non_camel_case_types, dead_code)]\npub mod raw {\n");
    out.push_str("    #[allow(unused_imports)]\n    use super::*;\n\n");
    out.push_str("    #[allow(non_camel_case_types, dead_code)]\n");
    out.push_str("    unsafe extern \"C\" {\n");
    for f in exported {
        let mut params = Vec::new();
        for i in 0..f.params.len() {
            params.push(raw_param(f, i, names)?);
        }
        let ret = raw_return(f, names)?;
        out.push_str(&format!(
            "        pub fn {}({}){};\n",
            f.name,
            params.join(", "),
            ret
        ));
    }
    out.push_str("    }\n}\n");
    Ok(out.trim_end().to_string())
}

fn emit_wrapper(f: &FnFact, names: &Names) -> Result<Option<String>, String> {
    if !f.annotations.iter().any(|a| a == "carat:total") {
        return Ok(None);
    }
    let mut sig: Vec<String> = Vec::new();
    let mut call: Vec<String> = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        let ident = param_ident(&p.name, i);
        let ctx = format!("parameter '{ident}' of '{}'", f.name);
        let ty = if p.ty.is_pointer || p.ty.written.contains('*') {
            let w = p.ty.written.trim();
            if w.contains("(*") {
                return Err(format!(
                    "function-pointer parameter '{ident}' of '{}' is not supported",
                    f.name
                ));
            }
            if w.matches('*').count() > 1 {
                return Err(format!(
                    "double pointer parameter '{ident}' of '{}' is not supported",
                    f.name
                ));
            }
            let pointee_w = strip_const(w.trim_end_matches('*').trim());
            if pointee_w == "void" {
                return Err(format!(
                    "void pointer parameter '{ident}' of '{}' has no safe Rust wrapper",
                    f.name
                ));
            }
            let inner = value_type(
                &TypeRef {
                    written: pointee_w.clone(),
                    canonical: String::new(),
                    is_pointer: false,
                    is_const: p.ty.pointee_const.unwrap_or(false),
                    is_volatile: false,
                    record_id: p.ty.record_id.clone(),
                    pointee_const: Some(false),
                    enum_id: p.ty.enum_id.clone(),
                },
                names,
                &ctx,
            )?;
            let reference = if p.ty.pointee_const.unwrap_or(false) {
                format!("&{inner}")
            } else {
                format!("&mut {inner}")
            };
            reference
        } else {
            value_type(&p.ty, names, &ctx)?
        };
        sig.push(format!("{ident}: {ty}"));
        call.push(ident);
    }
    let ret = if !f.return_type.is_pointer && f.return_type.written.trim() == "void" {
        None
    } else {
        Some(value_type(&f.return_type, names, &format!("return of '{}'", f.name))?)
    };
    let mut out = String::new();
    out.push_str("#[allow(non_camel_case_types, dead_code)]\n");
    match ret {
        Some(ty) => {
            out.push_str(&format!(
                "pub fn {}({}) -> {ty} {{\n    unsafe {{ raw::{}({}) }}\n}}",
                f.name,
                sig.join(", "),
                f.name,
                call.join(", ")
            ));
        }
        None => {
            out.push_str(&format!(
                "pub fn {}({}) {{\n    unsafe {{ raw::{}({}) }}\n}}",
                f.name,
                sig.join(", "),
                f.name,
                call.join(", ")
            ));
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::*;

    // ---- fixtures ---------------------------------------------------------

    fn tr(written: &str, pointer: bool, pointee_const: Option<bool>) -> TypeRef {
        TypeRef {
            written: written.to_string(),
            canonical: "HOST_DEPENDENT_BOGUS".to_string(),
            is_pointer: pointer,
            is_const: false,
            is_volatile: false,
            record_id: None,
            pointee_const,
            enum_id: None,
        }
    }

    fn value(written: &str) -> TypeRef {
        tr(written, false, Some(false))
    }

    fn param(name: &str, ty: TypeRef) -> ParamFact {
        ParamFact {
            name: name.to_string(),
            ty,
            array_len: None,
        }
    }

    fn fn_fact(name: &str, params: Vec<ParamFact>, ret: TypeRef, annotations: &[&str]) -> FnFact {
        FnFact {
            key: name.to_string(),
            name: name.to_string(),
            file: "examples/fixture.c".to_string(),
            linkage: "external".to_string(),
            defined: true,
            annotations: annotations.iter().map(|a| a.to_string()).collect(),
            return_type: ret,
            params,
            calls: vec![],
            fn_refs: vec![],
            indirect_calls: 0,
            atomics: 0,
            atomic_ops: vec![],
            trap_sites: 0,
            variable_copies: 0,
            inline_asm: 0,
            dyn_stack_allocs: 0,
            complexity: 1,
            body_range: None,
        }
    }

    fn decl(name: &str, header: &str, ret: TypeRef, params: Vec<TypeRef>) -> DeclFact {
        DeclFact {
            name: name.to_string(),
            file: header.to_string(),
            line: 1,
            linkage: "external".to_string(),
            return_type: ret,
            params,
        }
    }

    fn field(name: &str, ty: TypeRef, private: bool, offset: u64) -> FieldFact {
        FieldFact {
            name: name.to_string(),
            ty,
            is_private: private,
            array_len: None,
            offset_bytes: Some(offset),
            element_type: None,
        }
    }

    fn array_field(
        name: &str,
        written: &str,
        elem: TypeRef,
        len: &str,
        private: bool,
        offset: u64,
    ) -> FieldFact {
        FieldFact {
            name: name.to_string(),
            ty: tr(written, false, Some(false)),
            is_private: private,
            array_len: Some(len.to_string()),
            offset_bytes: Some(offset),
            element_type: Some(elem),
        }
    }

    fn record(
        id: &str,
        typedefs: &[&str],
        header: &str,
        fields: Vec<FieldFact>,
        size: u64,
        align: u64,
    ) -> RecordFact {
        RecordFact {
            id: id.to_string(),
            name: None,
            typedef_names: Some(typedefs.iter().map(|s| s.to_string()).collect()),
            tag: "struct".to_string(),
            is_anonymous: true,
            decl_file: header.to_string(),
            enclosing_fn: None,
            fields,
            size_bytes: size,
            align_bytes: align,
            padding_bytes: 0,
        }
    }

    fn base(module: &str, header: &str) -> FactsDoc {
        FactsDoc {
            schema: "carat.facts/1".to_string(),
            module: module.to_string(),
            file: format!("examples/{module}.c"),
            header: Some(header.to_string()),
            habit_hash: "00000000deadbeef".to_string(),
            functions: vec![],
            declarations: vec![],
            bodies: vec![],
            records: vec![],
            enums: vec![],
            globals: vec![],
            datum: DatumFact {
                header: Some(header.to_string()),
                hash: None,
                items: vec![],
            },
            macros: vec![],
            preprocessor: PreprocessorFact {
                include_guard: true,
                header_conditionals: 0,
                includes: vec![],
                feature_test_macros: vec![],
            },
            claims: ClaimsFact {
                evidence_floor: None,
                laws: vec![],
                invariants: vec![],
                totals: vec![],
                generators: vec![],
            },
            diagnostics: vec![],
        }
    }

    type Lock = HashMap<String, BTreeMap<String, String>>;

    fn seal(facts: &mut FactsDoc, lock: &mut Lock, items: &[(&str, &str)]) {
        let map: BTreeMap<String, String> = items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        facts.datum.items = map
            .iter()
            .map(|(k, v)| DatumItem {
                key: k.clone(),
                hash: v.clone(),
                canonical: String::new(),
            })
            .collect();
        facts.datum.hash = Some(crate::datum::canonical_hash(&map));
        lock.insert(facts.datum.header.clone().unwrap(), map);
    }

    fn new_lock() -> Lock {
        HashMap::new()
    }

    // ---- golden canonical hashes -----------------------------------------

    #[test]
    fn canonical_hash_matches_golden_spsc_ring() {
        let golden: &[(&str, &str)] = &[
            ("FunctionDecl:law_empty_pop_refuses", "b340db2a4cc4902a"),
            ("FunctionDecl:law_full_push_refuses", "6171bd841b4f5bb2"),
            ("FunctionDecl:law_push_pop_restores_len", "b944060c3c7097d5"),
            ("FunctionDecl:law_push_then_pop_is_fifo", "c11f74c024d031b0"),
            ("FunctionDecl:spsc_ring_init", "3d681eff560aced3"),
            ("FunctionDecl:spsc_ring_invariant", "48942a523d8f9914"),
            ("FunctionDecl:spsc_ring_len", "8947565f82441f27"),
            ("FunctionDecl:spsc_ring_pop", "7d363cd3bc608db7"),
            ("FunctionDecl:spsc_ring_push", "e2c3588290e3b2b9"),
            ("Macro:SPSC_RING_CAP", "4b2623668a5f24f1"),
            ("Macro:SPSC_RING_MASK", "70103d791e572d38"),
            ("RecordDecl:#0", "8c206edb233bf174"),
            ("StaticAssertDecl:evidence_floor", "98b91efd8e74096a"),
            ("TypedefDecl:spsc_ring_t", "fa2fa5f98840af12"),
        ];
        let items: BTreeMap<String, String> = golden
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(crate::datum::canonical_hash(&items), "c56c58b69c49224e");
    }

    #[test]
    fn canonical_hash_matches_golden_ratelimit() {
        let golden: &[(&str, &str)] = &[
            ("EnumDecl:#1", "53a87d401770896a"),
            ("FunctionDecl:law_new_is_full", "c51bef7642ad1994"),
            ("FunctionDecl:law_refills_after_idle", "7399a38cc5726087"),
            ("FunctionDecl:law_refusal_means_empty", "6561a9d6a9d13f38"),
            ("FunctionDecl:law_take_frame", "327d15b3181c20b2"),
            ("FunctionDecl:law_take_spends_one", "7d751c2e3f2da418"),
            ("FunctionDecl:ratelimit_capacity", "58aa0efd1fc6abdc"),
            ("FunctionDecl:ratelimit_invariant", "5434bf93ce8525f5"),
            ("FunctionDecl:ratelimit_last", "a6e9915145e33112"),
            ("FunctionDecl:ratelimit_new", "94ef342e0605acf0"),
            ("FunctionDecl:ratelimit_refill_per_s", "0ce89b516fefe679"),
            ("FunctionDecl:ratelimit_take", "6ff5b3907f5f00cb"),
            ("FunctionDecl:ratelimit_tokens", "d779f6c846967946"),
            ("RecordDecl:#0", "ff7dd28f206eb27e"),
            ("StaticAssertDecl:evidence_floor", "98b91efd8e74096a"),
            ("TypedefDecl:ratelimit_bucket", "213d7ce86ad81e95"),
            ("TypedefDecl:ratelimit_error", "479a991dbec18024"),
        ];
        let items: BTreeMap<String, String> = golden
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(crate::datum::canonical_hash(&items), "d3c936da6f18c384");
    }

    // ---- fail-closed facts -------------------------------------------------

    #[test]
    fn stale_pointee_const_fails_closed() {
        let mut facts = base("stale", "examples/stale.h");
        facts.functions.push(fn_fact(
            "stale_fn",
            vec![param("p", tr("const uint32_t *", true, None))],
            value("void"),
            &[],
        ));
        assert_eq!(ensure_not_stale(&facts).unwrap_err(), STALE_FACTS);
    }

    #[test]
    fn stale_offset_bytes_fails_closed() {
        let mut facts = base("stale", "examples/stale.h");
        let mut f = field("x", value("uint32_t"), false, 0);
        f.offset_bytes = None;
        facts
            .records
            .push(record("0x1", &["stale_t"], "examples/stale.h", vec![f], 4, 4));
        assert_eq!(ensure_not_stale(&facts).unwrap_err(), STALE_FACTS);
    }

    #[test]
    fn missing_header_key_fails_closed_even_with_empty_items() {
        let mut facts = base("gap", "examples/gap.h");
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        lock.clear();
        // An empty items list must not allow a missing header entry to pass.
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert_eq!(
            err,
            "datum header 'examples/gap.h' has no entry in datum.lock"
        );
    }

    #[test]
    fn datum_hash_mismatch_fails_closed() {
        let mut facts = base("drift", "examples/drift.h");
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[("FunctionDecl:f", "1111111111111111")]);
        facts.datum.hash = Some("2222222222222222".to_string());
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("datum hash mismatch"), "{err}");
    }

    // ---- naming ------------------------------------------------------------

    #[test]
    fn multi_typedef_picks_referenced_primary() {
        let tokens: BTreeSet<String> = ["carat_instant".to_string()].into_iter().collect();
        let typedefs = vec!["carat_duration".to_string(), "carat_instant".to_string()];
        assert_eq!(
            primary_name(&None, &typedefs, &tokens, "record").unwrap(),
            "carat_instant"
        );
    }

    #[test]
    fn unreferenced_alias_is_not_emitted() {
        let header = "examples/alias.h";
        let mut facts = base("alias", header);
        facts.records.push(record(
            "0x1",
            &["carat_duration", "carat_instant"],
            header,
            vec![
                field("sec", value("uint64_t"), false, 0),
                field("nsec", value("uint32_t"), false, 8),
            ],
            16,
            8,
        ));
        let mut last = value("carat_instant");
        last.record_id = Some("0x1".to_string());
        facts.records.push(record(
            "0x2",
            &["holder_t"],
            header,
            vec![field("last", last, false, 0)],
            16,
            8,
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(out.contains("pub struct carat_instant {"), "{out}");
        assert!(!out.contains("pub struct carat_duration"), "{out}");
        assert!(!out.contains("pub type carat_duration"), "{out}");
    }

    // ---- struct surface ----------------------------------------------------

    fn cacheline_facts() -> (FactsDoc, Lock) {
        let header = "examples/cacheline.h";
        let mut facts = base("cacheline", header);
        facts.records.push(record(
            "0x1",
            &["cacheline_slot_t"],
            header,
            vec![
                field("_epoch", value("uint64_t"), true, 0),
                array_field(
                    "_pad",
                    "uint8_t[36]",
                    value("uint8_t"),
                    "36",
                    true,
                    8,
                ),
                array_field("shape", "int64_t[8]", value("int64_t"), "8", false, 64),
            ],
            128,
            64,
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[("RecordDecl:#0", "8c206edb233bf174")]);
        (facts, lock)
    }

    #[test]
    fn cacheline_slot_layout_and_privacy() {
        let (facts, lock) = cacheline_facts();
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(out.contains("#[repr(C, align(64))]"), "{out}");
        assert!(out.contains("    _epoch: u64,"), "{out}");
        assert!(out.contains("    _pad: [u8; 36],"), "{out}");
        assert!(out.contains("    pub shape: [i64; 8],"), "{out}");
        assert!(out.contains("pub const fn zeroed() -> Self"), "{out}");
        assert!(
            out.contains("assert!(core::mem::offset_of!(cacheline_slot_t, _epoch) == 0);"),
            "{out}"
        );
        assert!(
            out.contains("assert!(core::mem::size_of::<cacheline_slot_t>() == 128);"),
            "{out}"
        );
        assert!(!out.contains("Eq, Default)]"), "{out}");
    }

    #[test]
    fn public_struct_with_small_array_derives_default() {
        let header = "examples/small.h";
        let mut facts = base("small", header);
        facts.records.push(record(
            "0x1",
            &["small_t"],
            header,
            vec![
                field("a", value("uint32_t"), false, 0),
                array_field("b", "uint8_t[8]", value("uint8_t"), "8", false, 4),
            ],
            12,
            4,
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(
            out.contains("#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]"),
            "{out}"
        );
        assert!(!out.contains("pub const fn zeroed"), "{out}");
    }

    #[test]
    fn enums_are_transparent_newtypes() {
        let header = "examples/enum.h";
        let mut facts = base("enum", header);
        facts.enums.push(EnumFact {
            id: "0x9".to_string(),
            name: None,
            typedef_names: vec!["fixture_error".to_string()],
            decl_file: header.to_string(),
            decl_line: 3,
            size_bytes: 4,
            is_signed: true,
            underlying_type: value("int"),
            variants: vec![
                EnumVariantFact {
                    name: "FIXTURE_OK".to_string(),
                    value: 0,
                },
                EnumVariantFact {
                    name: "FIXTURE_BAD".to_string(),
                    value: -1,
                },
            ],
        });
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(
            out.contains("pub struct fixture_error(pub i32);"),
            "{out}"
        );
        assert!(
            out.contains("pub const FIXTURE_BAD: Self = Self(-1);"),
            "{out}"
        );
    }

    #[test]
    fn integer_macros_emit_typed_constants() {
        let header = "examples/consts.h";
        let mut facts = base("consts", header);
        facts.macros.push(MacroFact {
            name: "FIXTURE_CAP".to_string(),
            file: header.to_string(),
            line: 3,
            is_function_like: false,
            params: vec![],
            variadic: false,
            body: "8u".to_string(),
        });
        facts.macros.push(MacroFact {
            name: "FIXTURE_MASK".to_string(),
            file: header.to_string(),
            line: 4,
            is_function_like: false,
            params: vec![],
            variadic: false,
            body: "(FIXTURE_CAP - 1u)".to_string(),
        });
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(out.contains("pub const FIXTURE_CAP: u32 = 8;"), "{out}");
        assert!(!out.contains("FIXTURE_MASK"), "{out}");
    }

    // ---- unsupported constructs -------------------------------------------

    fn function_case(written: &str, pointer: bool, array_len: Option<&str>) -> (FactsDoc, Lock) {
        let header = "examples/unsupported.h";
        let mut facts = base("unsupported", header);
        let ty = tr(written, pointer, Some(false));
        let mut p = param("arg", ty.clone());
        p.array_len = array_len.map(|s| s.to_string());
        facts
            .functions
            .push(fn_fact("fixture_fn", vec![p], value("void"), &[]));
        facts.declarations.push(decl(
            "fixture_fn",
            header,
            value("void"),
            vec![ty],
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        (facts, lock)
    }

    #[test]
    fn void_pointer_fails_closed() {
        let (facts, lock) = function_case("void *", true, None);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("void pointer"), "{err}");
    }

    #[test]
    fn double_pointer_fails_closed() {
        let (facts, lock) = function_case("uint32_t **", true, None);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("double pointer"), "{err}");
    }

    #[test]
    fn array_parameter_fails_closed() {
        let (facts, lock) = function_case("uint32_t *", true, Some("4"));
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("array-typed parameter"), "{err}");
    }

    #[test]
    fn volatile_parameter_fails_closed() {
        let (facts, lock) = function_case("volatile uint32_t *", true, None);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("volatile"), "{err}");
    }

    #[test]
    fn union_record_fails_closed() {
        let header = "examples/union.h";
        let mut facts = base("union", header);
        let mut u = record(
            "0x1",
            &["fixture_union"],
            header,
            vec![field("u", value("uint32_t"), false, 0)],
            4,
            4,
        );
        u.tag = "union".to_string();
        facts.records.push(u);
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("union records are not supported"), "{err}");
    }

    #[test]
    fn bitfield_offsets_fail_closed() {
        let header = "examples/bits.h";
        let mut facts = base("bits", header);
        facts.records.push(record(
            "0x1",
            &["fixture_bits"],
            header,
            vec![
                field("a", value("int"), false, 0),
                field("b", value("int"), false, 0),
            ],
            4,
            4,
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("bitfields are not supported"), "{err}");
    }

    #[test]
    fn unnamed_record_fails_closed() {
        let header = "examples/anon.h";
        let mut facts = base("anon", header);
        facts.records.push(record(
            "0x1",
            &[],
            header,
            vec![field("x", value("uint32_t"), false, 0)],
            4,
            4,
        ));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let err = emit_with_lock(&facts, &lock, "datum.lock").unwrap_err();
        assert!(err.contains("no typedef_names"), "{err}");
    }

    // ---- no host-dependent leak -------------------------------------------

    #[test]
    fn output_never_carries_canonical_strings() {
        let (facts, lock) = cacheline_facts();
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(!out.contains("HOST_DEPENDENT_BOGUS"), "{out}");
        assert!(!out.contains("unsigned long long"), "{out}");
    }

    #[test]
    fn safe_wrappers_delegate_for_total_functions() {
        let header = "examples/wrap.h";
        let mut facts = base("wrap", header);
        facts.records.push(record(
            "0x1",
            &["wrap_t"],
            header,
            vec![field("x", value("uint32_t"), false, 0)],
            4,
            4,
        ));
        let mut ro = tr("const wrap_t *", true, Some(true));
        ro.record_id = Some("0x1".to_string());
        let mut rw = tr("wrap_t *", true, Some(false));
        rw.record_id = Some("0x1".to_string());
        facts.functions.push(fn_fact(
            "wrap_read",
            vec![param("r", ro.clone())],
            value("uint32_t"),
            &["carat:total"],
        ));
        facts.functions.push(fn_fact(
            "wrap_write",
            vec![param("r", rw.clone())],
            value("void"),
            &["carat:total"],
        ));
        facts
            .declarations
            .push(decl("wrap_read", header, value("uint32_t"), vec![ro]));
        facts
            .declarations
            .push(decl("wrap_write", header, value("void"), vec![rw]));
        let mut lock = new_lock();
        seal(&mut facts, &mut lock, &[]);
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(
            out.contains("pub fn wrap_read(r: &wrap_t) -> u32"),
            "{out}"
        );
        assert!(out.contains("pub fn wrap_write(r: &mut wrap_t)"), "{out}");
        assert!(out.contains("raw::wrap_read(r)"), "{out}");
        assert!(out.contains("pub fn wrap_read(r: *const wrap_t) -> u32;"), "{out}");
        assert!(out.contains("pub fn wrap_write(r: *mut wrap_t);"), "{out}");
    }

    // ---- ledger ------------------------------------------------------------

    fn ledger_facts(module: &str) -> FactsDoc {
        let mut facts = base(module, "examples/ledger.h");
        facts.datum.hash = Some("aaaaaaaaaaaaaaaa".to_string());
        facts.habit_hash = "bbbbbbbbbbbbbbbb".to_string();
        facts.claims.laws.push(LawClaim {
            name: "law_fixture".to_string(),
            status: "proposed".to_string(),
        });
        facts.claims.invariants.push("fixture_invariant".to_string());
        facts.claims.totals.push("fixture_total".to_string());
        facts
    }

    fn ledger_entry(module: &str, claim: &str, grade: &str, datum: &str, habit: &str) -> String {
        format!(
            "{{\"module\":\"{module}\",\"claim\":\"{claim}\",\"grade\":\"{grade}\",\"datum\":\"{datum}\",\"habit\":\"{habit}\"}}"
        )
    }

    fn proven_ledger(module: &str) -> String {
        let d = "aaaaaaaaaaaaaaaa";
        let h = "bbbbbbbbbbbbbbbb";
        let rows = [
            ledger_entry(module, "law_fixture", "proven", d, h),
            ledger_entry(module, "fixture_invariant:establish", "proven", d, h),
            ledger_entry(module, "fixture_invariant:preserve", "proven", d, h),
            ledger_entry(module, "fixture_total", "proven", d, h),
        ];
        format!("[{}]", rows.join(","))
    }

    #[test]
    fn ledger_accepts_fresh_proven_claims() {
        let facts = ledger_facts("fixture");
        verify_ledger(&facts, &proven_ledger("fixture"), "ledger.json").unwrap();
    }

    #[test]
    fn ledger_accepts_modules_with_no_invariants() {
        let facts = base("smoke", "examples/smoke.h");
        verify_ledger(&facts, "[]", "ledger.json").unwrap();
    }

    #[test]
    fn ledger_rejects_missing_claim() {
        let facts = ledger_facts("fixture");
        let d = "aaaaaaaaaaaaaaaa";
        let h = "bbbbbbbbbbbbbbbb";
        let rows = [
            ledger_entry("fixture", "law_fixture", "proven", d, h),
            ledger_entry("fixture", "fixture_invariant:establish", "proven", d, h),
            ledger_entry("fixture", "fixture_invariant:preserve", "proven", d, h),
        ];
        let err =
            verify_ledger(&facts, &format!("[{}]", rows.join(",")), "ledger.json").unwrap_err();
        assert!(err.contains("has no claim 'fixture_total'"), "{err}");
    }

    #[test]
    fn ledger_rejects_stale_datum() {
        let facts = ledger_facts("fixture");
        let h = "bbbbbbbbbbbbbbbb";
        let rows = [
            ledger_entry("fixture", "law_fixture", "proven", "cccccccccccccccc", h),
            ledger_entry("fixture", "fixture_invariant:establish", "proven", "aaaaaaaaaaaaaaaa", h),
            ledger_entry("fixture", "fixture_invariant:preserve", "proven", "aaaaaaaaaaaaaaaa", h),
            ledger_entry("fixture", "fixture_total", "proven", "aaaaaaaaaaaaaaaa", h),
        ];
        let err =
            verify_ledger(&facts, &format!("[{}]", rows.join(",")), "ledger.json").unwrap_err();
        assert!(err.contains("stale (datum"), "{err}");
    }

    #[test]
    fn ledger_rejects_refuted_claim() {
        let facts = ledger_facts("fixture");
        let d = "aaaaaaaaaaaaaaaa";
        let h = "bbbbbbbbbbbbbbbb";
        let rows = [
            ledger_entry("fixture", "law_fixture", "refuted", d, h),
            ledger_entry("fixture", "fixture_invariant:establish", "proven", d, h),
            ledger_entry("fixture", "fixture_invariant:preserve", "proven", d, h),
            ledger_entry("fixture", "fixture_total", "proven", d, h),
        ];
        let err =
            verify_ledger(&facts, &format!("[{}]", rows.join(",")), "ledger.json").unwrap_err();
        assert!(err.contains("is 'refuted', not proven"), "{err}");
    }

    #[test]
    fn identity_block_is_present_and_const() {
        let (facts, lock) = cacheline_facts();
        let out = emit_with_lock(&facts, &lock, "datum.lock").unwrap();
        assert!(out.contains("pub const MODULE: &str = \"cacheline\";"), "{out}");
        assert!(
            out.contains("pub const DATUM_HEADER: &str = \"examples/cacheline.h\";"),
            "{out}"
        );
        assert!(out.contains("pub const HABIT_HASH: &str = \"00000000deadbeef\";"), "{out}");
        assert!(out.contains("pub const EVIDENCE_FLOOR: Option<&str> = None;"), "{out}");
        assert!(out.contains("pub const fn assert_datum_hash(expected: &str)"), "{out}");
        assert!(!out.contains("#!["), "no inner attributes: {out}");
        assert!(out.ends_with('\n'), "{out}");
    }
}
