use crate::config::{CaratConfig, RequestCtx};
use crate::facts::{load_facts, CastFact, FactsDoc, FnFact, RecordFact, TypeRef};
use crate::program::{
    claims_of, default_files, facts_to_module, format_bound, module_name, Fn, Program, Tier, INF,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct Diag {
    pub schema: &'static str,
    pub code: String,
    pub module: String,
    #[serde(rename = "fn", skip_serializing_if = "Option::is_none")]
    pub fn_name: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    pub severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub witness: Option<serde_json::Value>,
}

impl Diag {
    pub fn err(code: &str, module: &str, fn_name: Option<&str>, message: String, patch: Option<String>) -> Self {
        Self {
            schema: "carat.diagnostic/1",
            code: code.to_string(),
            module: module.to_string(),
            fn_name: fn_name.map(|s| s.to_string()),
            message,
            patch,
            severity: "error",
            witness: None,
        }
    }

    pub fn note(code: &str, module: &str, fn_name: Option<&str>, message: String, patch: Option<String>) -> Self {
        Self {
            schema: "carat.diagnostic/1",
            code: code.to_string(),
            module: module.to_string(),
            fn_name: fn_name.map(|s| s.to_string()),
            message,
            patch,
            severity: "note",
            witness: None,
        }
    }

    pub fn with_witness(
        code: &str,
        module: &str,
        fn_name: Option<&str>,
        message: String,
        patch: Option<String>,
        witness: serde_json::Value,
    ) -> Self {
        Self {
            schema: "carat.diagnostic/1",
            code: code.to_string(),
            module: module.to_string(),
            fn_name: fn_name.map(|s| s.to_string()),
            message,
            patch,
            severity: "error",
            witness: Some(witness),
        }
    }

    pub fn to_json_string(&self) -> String {
        let dj = DiagJson {
            schema: self.schema,
            code: &self.code,
            module: &self.module,
            fn_name: self.fn_name.as_deref(),
            message: &self.message,
            patch: self.patch.as_deref(),
            severity: self.severity,
            witness: self.witness.as_ref(),
        };
        serde_json::to_string(&dj).unwrap()
    }
}

// Rename `fn_name` to `"fn"` in JSON output!
#[derive(Serialize)]
struct DiagJson<'a> {
    schema: &'static str,
    code: &'a str,
    module: &'a str,
    #[serde(rename = "fn", skip_serializing_if = "Option::is_none")]
    fn_name: Option<&'a str>,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    patch: Option<&'a str>,
    severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    witness: Option<&'a serde_json::Value>,
}

fn check_fn(p: &mut Program, f: &Fn, diags: &mut Vec<Diag>) {
    if f.internal && f.has_boundary_ann() {
        diags.push(Diag::err(
            "CARAT-ALLOW-001",
            &f.module,
            Some(&f.name),
            format!(
                "static function '{}' cannot declare CARAT_LIB or CARAT_CAPABILITY: boundaries must live in the datum",
                f.name
            ),
            Some("remove the boundary annotation, or declare a reviewed public boundary in the datum".to_string()),
        ));
    }
    if f.boundary() {
        return;
    }
    let m = p.measure(f, &[]);
    let is_main = f.name == "main";
    let pub_fn = !f.internal;
    if pub_fn && !is_main {
        let prefix = if f.module.starts_with("carat_") {
            "carat_".to_string()
        } else {
            format!("{}_", f.module)
        };
        if !f.name.starts_with(&prefix) {
            diags.push(Diag::err(
                "CARAT-NAME-001",
                &f.module,
                Some(&f.name),
                format!("public function '{}' does not start with '{prefix}'", f.name),
                Some(format!("rename to {prefix}{} or make it static", f.name)),
            ));
        }
    }
    let dc = f.declared_cost();
    for &(k, v) in &dc {
        let got = m.cost_of(k);
        if got > v {
            let why: Vec<&str> = m
                .derivation
                .iter()
                .filter(|s| s.kind == k)
                .map(|s| s.detail.as_str())
                .collect();
            let why_s = if why.is_empty() {
                String::new()
            } else {
                format!(" ({})", why.join("; "))
            };
            let patch = if got >= INF {
                format!("declare a {k} ceiling in the callee's datum, or raise this one")
            } else {
                format!("raise to {k}={got} (a weakening: needs a signature) or remove the cost")
            };
            diags.push(Diag::err(
                "CARAT-COST-001",
                &f.module,
                Some(&f.name),
                format!(
                    "cost ceiling {k}={v} exceeded: measured {}{why_s}",
                    format_bound(got)
                ),
                Some(patch),
            ));
        } else if v > 0 && got < v {
            diags.push(Diag::note(
                "CARAT-SLACK-001",
                &f.module,
                Some(&f.name),
                format!("cost ceiling {k}={v}, measured {got}"),
                Some(format!("tighten to {k}={got}")),
            ));
        }
    }
    // Preserve COST_KINDS order if multiple costs failed? BTreeMap iterates alphabetically;
    // TS `Object.entries(dc)` iterates in insertion order (`copy, alloc, rc, guard, dispatch, sync` or `CARAT_COST` order).
    // Wait: let's keep COST_KINDS order? No, `declared_cost` in TS preserves `CARAT_COST` string order!
    // Let's check: usually `CARAT_COST` has 1-2 keys; `BTreeMap` vs `Vec` is easy to keep in insertion order if needed,
    // we'll verify against `tests/golden/diagnostics.json`!
    for s in &m.sinks {
        diags.push(Diag::err(
            "CARAT-AUTH-001",
            &f.module,
            Some(&f.name),
            format!(
                "ambient authority: {} reaches the OS ({}) outside a capability",
                s.detail, s.kind
            ),
            Some(format!(
                "take a carat_cap_{} parameter and call its capability function",
                s.kind
            )),
        ));
    }
    if !is_main {
        for g in &m.grants {
            diags.push(Diag::err(
                "CARAT-AUTH-003",
                &f.module,
                Some(&f.name),
                format!("{}() creates a capability; only main may grant", g.fn_name),
                Some("take the capability as a parameter".to_string()),
            ));
        }
    }
    if pub_fn && !is_main {
        let ceiling = f.declared_uses();
        let extra: Vec<String> = m
            .uses
            .iter()
            .filter(|u| !ceiling.contains(u))
            .cloned()
            .collect();
        if !extra.is_empty() {
            let mut merged = ceiling.clone();
            for e in &extra {
                if !merged.contains(e) {
                    merged.push(e.clone());
                }
            }
            diags.push(Diag::err(
                "CARAT-AUTH-002",
                &f.module,
                Some(&f.name),
                format!(
                    "uses [{}] exceeds the datum's ceiling uses [{}]",
                    m.uses.join(", "),
                    ceiling.join(", ")
                ),
                Some(format!(
                    "CARAT_USES(\"{}\") (a weakening: needs a signature)",
                    merged.join(",")
                )),
            ));
        }
        let slack: Vec<String> = ceiling
            .iter()
            .filter(|u| !m.uses.contains(u))
            .cloned()
            .collect();
        if !slack.is_empty() {
            let kept: Vec<String> = ceiling
                .iter()
                .filter(|u| m.uses.contains(u))
                .cloned()
                .collect();
            diags.push(Diag::note(
                "CARAT-SLACK-002",
                &f.module,
                Some(&f.name),
                format!("declared uses [{}] but never reaches them", slack.join(", ")),
                Some(format!("CARAT_USES(\"{}\")", kept.join(","))),
            ));
        }
    }
    for r in &m.raw {
        diags.push(Diag::err(
            "CARAT-CONC-002",
            &f.module,
            Some(&f.name),
            format!(
                "unstructured concurrency: {}; a thread with no owner and no end",
                r.detail
            ),
            Some("use carat_scope_spawn inside a carat_scope".to_string()),
        ));
    }
    if pub_fn && !is_main {
        let declared = f
            .ann_value("carat:concurrency:")
            .or_else(|| if f.has("carat:observer") { Some("sequential") } else { None });
        let ceiling_str = declared.unwrap_or("tasks");
        let ceiling = Tier::parse(ceiling_str).unwrap_or(Tier::Tasks);
        if m.tier > ceiling {
            diags.push(Diag::err(
                "CARAT-CONC-001",
                &f.module,
                Some(&f.name),
                format!(
                    "concurrency ceiling '{ceiling_str}'{} exceeded: measured '{}'",
                    if declared.is_some() { "" } else { " (default)" },
                    m.tier.as_str()
                ),
                Some(format!(
                    "CARAT_CONCURRENCY(\"{}\") (a weakening: needs a signature)",
                    m.tier.as_str()
                )),
            ));
        } else if m.tier < ceiling {
            diags.push(Diag::note(
                "CARAT-SLACK-003",
                &f.module,
                Some(&f.name),
                format!(
                    "concurrency ceiling '{ceiling_str}'{}, measured '{}'",
                    if declared.is_some() { "" } else { " (default)" },
                    m.tier.as_str()
                ),
                Some(format!("CARAT_CONCURRENCY(\"{}\")", m.tier.as_str())),
            ));
        }
    }
    if f.has("carat:stack:bounded") && !m.bounded {
        let notes = if m.notes.is_empty() {
            "an indirect call or a callee without a bounded stack".to_string()
        } else {
            m.notes.join("; ")
        };
        diags.push(Diag::err(
            "CARAT-STACK-001",
            &f.module,
            Some(&f.name),
            format!("stack: bounded, but {notes} is reachable"),
            Some("remove the cycle or the indirect call".to_string()),
        ));
    }
    if f.has("carat:parser") && !f.has("carat:total") {
        diags.push(Diag::err(
            "CARAT-PARSE-001",
            &f.module,
            Some(&f.name),
            "a parser must be total".to_string(),
            Some("add CARAT_TOTAL".to_string()),
        ));
    }
    let mut seen_banned = HashSet::new();
    for s in &m.banned {
        if !seen_banned.insert(s.detail.clone()) {
            continue;
        }
        let code = if s.kind == "stack" {
            "CARAT-BAN-002"
        } else {
            "CARAT-BAN-001"
        };
        let patch = s.detail.split("; use ").nth(1).unwrap_or("").to_string();
        diags.push(Diag::err(
            code,
            &f.module,
            Some(&f.name),
            format!("banned: {}", s.detail),
            Some(patch),
        ));
    }
    for s in &m.foreign {
        diags.push(Diag::err(
            "CARAT-FFI-001",
            &f.module,
            Some(&f.name),
            s.detail.clone(),
            Some("add the function to the foreign datum table, or wrap it in a capability".to_string()),
        ));
    }
}

fn is_allow_kind(k: &str) -> bool {
    matches!(
        k,
        "CompoundStmt"
            | "DeclStmt"
            | "IfStmt"
            | "ForStmt"
            | "WhileStmt"
            | "DoStmt"
            | "SwitchStmt"
            | "CaseStmt"
            | "DefaultStmt"
            | "BreakStmt"
            | "ContinueStmt"
            | "ReturnStmt"
            | "GotoStmt"
            | "LabelStmt"
            | "NullStmt"
            | "AttributedStmt"
            | "VarDecl"
            | "ParmVarDecl"
            | "FunctionDecl"
            | "RecordDecl"
            | "FieldDecl"
            | "EnumDecl"
            | "EnumConstantDecl"
            | "TypedefDecl"
            | "StaticAssertDecl"
            | "IndirectFieldDecl"
            | "DeclRefExpr"
            | "IntegerLiteral"
            | "CharacterLiteral"
            | "FloatingLiteral"
            | "StringLiteral"
            | "CXXBoolLiteralExpr"
            | "CXXNullPtrLiteralExpr"
            | "ParenExpr"
            | "UnaryOperator"
            | "BinaryOperator"
            | "CompoundAssignOperator"
            | "ConditionalOperator"
            | "CallExpr"
            | "MemberExpr"
            | "ArraySubscriptExpr"
            | "ImplicitCastExpr"
            | "CStyleCastExpr"
            | "CompoundLiteralExpr"
            | "InitListExpr"
            | "DesignatedInitExpr"
            | "ImplicitValueInitExpr"
            | "UnaryExprOrTypeTraitExpr"
            | "OffsetOfExpr"
            | "ConstantExpr"
            | "ExprWithCleanups"
            | "MaterializeTemporaryExpr"
            | "PredefinedExpr"
            | "AtomicExpr"
            | "RecoveryExpr"
            | "AnnotateAttr"
            | "WarnUnusedResultAttr"
            | "FallThroughAttr"
            | "UnusedAttr"
            | "MaybeUnusedAttr"
            | "AlignedAttr"
    )
}

fn is_cast_implicit(k: &str) -> bool {
    matches!(
        k,
        "LValueToRValue"
            | "IntegralCast"
            | "IntegralToBoolean"
            | "PointerToBoolean"
            | "FloatingToBoolean"
            | "ArrayToPointerDecay"
            | "FunctionToPointerDecay"
            | "BuiltinFnToFnPtr"
            | "NoOp"
            | "NullToPointer"
            | "IntegralToFloating"
            | "FloatingCast"
            | "FloatingToIntegral"
            | "ToVoid"
            | "AtomicToNonAtomic"
            | "NonAtomicToAtomic"
    )
}

fn is_cast_explicit(k: &str) -> bool {
    matches!(
        k,
        "IntegralCast"
            | "NoOp"
            | "ToVoid"
            | "IntegralToFloating"
            | "FloatingCast"
            | "FloatingToIntegral"
            | "IntegralToBoolean"
            | "NullToPointer"
    )
}

struct Regexes {
    voidp: Regex,
    bytep: Regex,
    ptr_end: Regex,
    long_re: Regex,
    long_long_re: Regex,
    byteish: Regex,
    pointee_end: Regex,
    cv_re: Regex,
    desig_re: Regex,
    stmt_kw: Regex,
    tok_paste: Regex,
    assign_op: Regex,
    call_or_cl: Regex,
    do_while: Regex,
}

impl Regexes {
    fn new() -> Self {
        Self {
            voidp: Regex::new(r"^(const\s+)?(volatile\s+)?void\s*\*\s*(const\s*|restrict\s*|volatile\s*)*$").unwrap(),
            bytep: Regex::new(r"^(const\s+)?(void|char|unsigned char|signed char|uint8_t|int8_t)\s*\*\s*(const\s*|restrict\s*|volatile\s*)*$").unwrap(),
            ptr_end: Regex::new(r"\*\s*(const\s*|restrict\s*|volatile\s*)*$").unwrap(),
            long_re: Regex::new(r"\blong\b").unwrap(),
            long_long_re: Regex::new(r"\blong long\b").unwrap(),
            byteish: Regex::new(r"^(void|char|unsigned char|signed char|uint8_t|int8_t)$").unwrap(),
            pointee_end: Regex::new(r"\s*\*\s*(const\s*)?$").unwrap(),
            cv_re: Regex::new(r"\b(const|volatile)\b").unwrap(),
            desig_re: Regex::new(r"\.\w+\s*=").unwrap(),
            stmt_kw: Regex::new(r"\b(if|else|for|while|do|switch|case|goto|return)\b").unwrap(),
            tok_paste: Regex::new(r"##").unwrap(),
            assign_op: Regex::new(r"(\+\+|--|[-+*/%&|^]=|<<=|>>=)").unwrap(),
            call_or_cl: Regex::new(r"\w\s*\(|\)\s*\{").unwrap(),
            do_while: Regex::new(r"(?s)^do\s*\{.*\}\s*while\s*\(\s*0\s*\)$").unwrap(),
        }
    }
}

fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|x| !x.is_empty())
        .map(|x| x.to_string())
        .collect()
}

fn is_project_file(f: &str) -> bool {
    !f.is_empty() && !f.starts_with('/')
}

fn is_runtime_file(f: &str) -> bool {
    f.starts_with("include/") || f.starts_with("src/")
}

/// True when `t` names something in module `m`: either exactly `m` or `m_...`
/// at a strict module boundary. `foo_bar` matches `foo_bar` and `foo_bar_t` but
/// never `foo_barbaz_fn`.
fn stem_matches(t: &str, m: &str) -> bool {
    if m.is_empty() {
        return false;
    }
    t == m || (t.len() > m.len() && t.starts_with(m) && t.as_bytes()[m.len()] == b'_')
}

/// The module a symbol belongs to, resolved against every module the check
/// actually loaded. Longest stem wins, so an underscored stem (`foo_bar`) owns
/// its own `foo_bar_*` surface instead of being folded into `foo`. Runtime
/// identifiers stay with the dialect.
fn owner_of(t: &str, known_modules: &BTreeSet<String>) -> String {
    if t == "carat" || t.starts_with("carat_") {
        return "carat".to_string();
    }
    let longest = known_modules
        .iter()
        .filter(|m| m.as_str() != "carat" && stem_matches(t, m))
        .max_by_key(|m| m.len());
    match longest {
        Some(m) => m.clone(),
        None => t.split('_').next().unwrap_or(t).to_string(),
    }
}

/// Every module stem this check can legitimately attribute a symbol to: the
/// loaded modules, plus the stem of every project header that contributed a
/// record or a declaration. Without the headers a single-file `carat check`
/// would forget the sibling stems its includes brought in.
fn known_modules_of(p: &Program, docs: &[FactsDoc]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in &p.modules {
        if !m.name.is_empty() {
            out.insert(m.name.clone());
        }
    }
    fn add_file(out: &mut BTreeSet<String>, f: &str) {
        if is_project_file(f) && !is_runtime_file(f) {
            let stem = module_name(f);
            if !stem.is_empty() {
                out.insert(stem);
            }
        }
    }
    for doc in docs {
        if !doc.module.is_empty() {
            out.insert(doc.module.clone());
        }
        for r in &doc.records {
            add_file(&mut out, &r.decl_file);
        }
        for d in &doc.declarations {
            add_file(&mut out, &d.file);
        }
    }
    out
}

fn module_owner(m: &str, f: &str) -> String {
    if is_runtime_file(f) {
        "carat".to_string()
    } else {
        m.to_string()
    }
}

fn is_ptr(re: &Regexes, t: &TypeRef) -> bool {
    t.is_pointer || re.ptr_end.is_match(t.written.trim()) || t.written.contains("(*")
}

fn cast_allowed(re: &Regexes, c: &CastFact) -> bool {
    let to = c.to.written.trim();
    let from = c.from.written.trim();
    if c.cast_kind == "BitCast" {
        if c.expr_kind == "ImplicitCastExpr" {
            return re.voidp.is_match(to) || re.voidp.is_match(from);
        }
        return re.bytep.is_match(to) || re.voidp.is_match(from);
    }
    if c.expr_kind == "ImplicitCastExpr" {
        is_cast_implicit(&c.cast_kind)
    } else {
        is_cast_explicit(&c.cast_kind)
    }
}

#[derive(Clone)]
struct PrivOrigin {
    owner: String,
    origin: String,
}

fn add_priv(mp: &mut HashMap<String, Vec<PrivOrigin>>, k: &str, items: &[PrivOrigin]) -> bool {
    let cur = mp.entry(k.to_string()).or_default();
    let mut changed = false;
    for it in items {
        if !cur
            .iter()
            .any(|x| x.owner == it.owner && x.origin == it.origin)
        {
            cur.push(it.clone());
            changed = true;
        }
    }
    changed
}

fn check_facts(
    ctx: &RequestCtx,
    p: &Program,
    doc: &FactsDoc,
    re: &Regexes,
    known: &BTreeSet<String>,
    diags: &mut Vec<Diag>,
) {
    let mod_name = &doc.module;

    // CARAT-CC-001
    for d in &doc.diagnostics {
        if d.severity == "error" || d.severity == "warning" {
            let flag = d
                .flag
                .as_ref()
                .map(|f| format!(" [{f}]"))
                .unwrap_or_default();
            diags.push(Diag::err(
                "CARAT-CC-001",
                mod_name,
                None,
                format!("{}:{}: {}: {}{flag}", d.file, d.line, d.severity, d.message),
                None,
            ));
        }
    }

    // Transitive private type graph
    let mut direct_private: HashMap<String, PrivOrigin> = HashMap::new();
    let mut contains_private: HashMap<String, Vec<PrivOrigin>> = HashMap::new();
    let mut field_owner: HashMap<String, (String, String)> = HashMap::new();

    let rec_names = |r: &RecordFact| -> Vec<String> {
        let mut names = Vec::new();
        if let Some(ref n) = r.name {
            names.push(n.clone());
        }
        if let Some(ref tns) = r.typedef_names {
            names.extend(tns.iter().cloned());
        }
        names
    };

    for r in &doc.records {
        let names = rec_names(r);
        let decl_owner = if r.decl_file.is_empty() {
            String::new()
        } else {
            module_owner(&module_name(&r.decl_file), &r.decl_file)
        };
        let primary = names
            .iter()
            .find(|n| owner_of(n, known) == decl_owner)
            .or_else(|| names.first())
            .cloned();
        if let Some(primary) = primary {
            let own = owner_of(&primary, known);
            field_owner.insert(r.id.clone(), (primary.clone(), own.clone()));
            if is_project_file(&r.decl_file) && r.fields.iter().any(|f| f.is_private) {
                let item = vec![PrivOrigin {
                    owner: own.clone(),
                    origin: primary.clone(),
                }];
                for nm in &names {
                    direct_private.insert(nm.clone(), item[0].clone());
                    add_priv(&mut contains_private, nm, &item);
                }
                add_priv(&mut contains_private, &r.id, &item);
            }
        }
    }

    let mut dirty = true;
    while dirty {
        dirty = false;
        for r in &doc.records {
            let mut found = Vec::new();
            for f in &r.fields {
                if let Some(ref rid) = f.ty.record_id {
                    if let Some(items) = contains_private.get(rid) {
                        found.extend(items.iter().cloned());
                    }
                }
                for w in words_of(&f.ty.written)
                    .into_iter()
                    .chain(words_of(&f.ty.canonical))
                {
                    if let Some(items) = contains_private.get(&w) {
                        found.extend(items.iter().cloned());
                    }
                }
            }
            if !found.is_empty() {
                if add_priv(&mut contains_private, &r.id, &found) {
                    dirty = true;
                }
                for nm in rec_names(r) {
                    if add_priv(&mut contains_private, &nm, &found) {
                        dirty = true;
                    }
                }
            }
        }
    }

    let foreign_private = |t: &TypeRef, here: &str, here_file: &str, direct_only: bool| -> Option<PrivOrigin> {
        let my_owner = module_owner(here, here_file);
        if !direct_only {
            if let Some(ref rid) = t.record_id {
                if let Some(items) = contains_private.get(rid) {
                    for p0 in items {
                        if p0.owner != my_owner {
                            return Some(p0.clone());
                        }
                    }
                }
            }
        }
        for w in words_of(&t.written)
            .into_iter()
            .chain(words_of(&t.canonical))
        {
            if direct_only {
                if let Some(dp) = direct_private.get(&w) {
                    if dp.owner != my_owner {
                        return Some(dp.clone());
                    }
                }
            } else if let Some(items) = contains_private.get(&w) {
                for p0 in items {
                    if p0.owner != my_owner {
                        return Some(p0.clone());
                    }
                }
            }
        }
        None
    };

    // CARAT-LINK-002 + CARAT-I-002 on declarations
    for d in &doc.declarations {
        if !is_project_file(&d.file)
            || is_runtime_file(&d.file)
            || d.linkage == "internal"
            || d.name == "main"
        {
            continue;
        }
        if owner_of(&d.name, known) != module_owner(&module_name(&d.file), &d.file) {
            diags.push(Diag::err(
                "CARAT-LINK-002",
                mod_name,
                Some(&d.name),
                format!(
                    "{} declares its own prototype of {}; C links by name, so a different signature here forges the call",
                    d.file, d.name
                ),
                Some(format!("include {}'s datum instead", owner_of(&d.name, known))),
            ));
        }
        if d.file.ends_with(".h")
            && re.long_re.is_match(&d.return_type.written)
            && !re.long_long_re.is_match(&d.return_type.written)
        {
            diags.push(Diag::note(
                "CARAT-I-002",
                mod_name,
                Some(&d.name),
                format!(
                    "'long' in the datum {}: 64 bits on LP64, 32 on Windows (LLP64)",
                    d.file
                ),
                Some("int64_t, uint64_t or size_t".to_string()),
            ));
        }
        for pt in &d.params {
            if d.file.ends_with(".h")
                && re.long_re.is_match(&pt.written)
                && !re.long_long_re.is_match(&pt.written)
            {
                diags.push(Diag::note(
                    "CARAT-I-002",
                    mod_name,
                    Some(&d.name),
                    format!(
                        "'long' in the datum {}: 64 bits on LP64, 32 on Windows (LLP64)",
                        d.file
                    ),
                    Some("int64_t, uint64_t or size_t".to_string()),
                ));
            }
        }
    }

    // Function bodies
    let pointee = |qt: &str| -> String {
        let s1 = re.pointee_end.replace(qt, "");
        let s2 = re.cv_re.replace_all(&s1, "");
        s2.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let fn_map: HashMap<&str, &FnFact> = doc
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();

    for b in &doc.bodies {
        if !is_project_file(&b.file) || ctx.is_dialect_header_path(&b.file) {
            continue;
        }
        let here = module_name(&b.file);
        let fobj = p.resolve(mod_name, &b.fn_name);
        let is_boundary = fobj.as_ref().map(|f| f.boundary()).unwrap_or(false);
        let fn_fact = fn_map.get(b.fn_name.as_str()).copied();

        if !is_boundary {
            for nk in &b.node_kinds {
                if !nk.kind.is_empty() && !nk.kind.ends_with("Type") && !is_allow_kind(&nk.kind) {
                    diags.push(Diag::err(
                        "CARAT-ALLOW-001",
                        mod_name,
                        Some(&b.fn_name),
                        format!("{} in {} is outside the Carat subset", nk.kind, b.fn_name),
                        Some("rewrite it with allowed constructs, or move it into a CARAT_LIB function (a reviewed boundary)".to_string()),
                    ));
                }
            }
        }

        for c in &b.casts {
            if c.expr_kind != "ImplicitCastExpr" {
                let t = if is_ptr(re, &c.to) {
                    foreign_private(&c.to, &here, &b.file, false)
                } else {
                    None
                }
                .or_else(|| {
                    if is_ptr(re, &c.from) {
                        foreign_private(&c.from, &here, &b.file, false)
                    } else {
                        None
                    }
                });
                if let Some(t) = t {
                    diags.push(Diag::err(
                        "CARAT-PRIV-003",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "a cast in {} converts a pointer to {}, forging or laundering it",
                            b.fn_name, t.origin
                        ),
                        Some(format!("no casts through {}'s private types", t.owner)),
                    ));
                }
            }
            if c.expr_kind == "ImplicitCastExpr" && re.voidp.is_match(c.to.written.trim()) && is_ptr(re, &c.from) {
                if let Some(t) = foreign_private(&c.from, &here, &b.file, false) {
                    diags.push(Diag::err(
                        "CARAT-PRIV-004",
                        mod_name,
                        Some(&b.fn_name),
                        format!("a pointer to {} is erased to void* in {}", t.origin, b.fn_name),
                        Some(format!("pass it only to {}'s functions", t.owner)),
                    ));
                }
            }
            if c.expr_kind == "ImplicitCastExpr" && re.voidp.is_match(c.from.written.trim()) && is_ptr(re, &c.to) {
                if let Some(t) = foreign_private(&c.to, &here, &b.file, false) {
                    diags.push(Diag::err(
                        "CARAT-PRIV-004",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "a void* becomes a pointer to {} in {} (C converts it silently)",
                            t.origin, b.fn_name
                        ),
                        Some(format!("obtain a {} only from {}", t.origin, t.owner)),
                    ));
                }
            }
            if !is_boundary && !cast_allowed(re, c) {
                let patch = if c.cast_kind == "PointerToIntegral" || c.cast_kind == "IntegralToPointer" {
                    "keep pointers as pointers; carry an index or a size_t offset instead".to_string()
                } else {
                    "memcpy into a value of the target type, or convert through the owning module's API".to_string()
                };
                diags.push(Diag::err(
                    "CARAT-ALLOW-002",
                    mod_name,
                    Some(&b.fn_name),
                    format!(
                        "{} {} cast from '{}' to '{}' in {} is outside the Carat subset",
                        if c.expr_kind == "ImplicitCastExpr" { "an implicit" } else { "a" },
                        c.cast_kind,
                        c.from.written,
                        c.to.written,
                        b.fn_name
                    ),
                    Some(patch),
                ));
            }
            if c.expr_kind == "CStyleCastExpr" {
                let to = &c.to.written;
                let from = &c.from.written;
                if is_ptr(re, &c.to) && is_ptr(re, &c.from) && !(to.contains("(*") || from.contains("(*")) {
                    let pt = pointee(to);
                    let pf = pointee(from);
                    if pt != pf && !re.byteish.is_match(&pt) && pf != "void" {
                        diags.push(Diag::err(
                            "CARAT-ALIAS-001",
                            mod_name,
                            Some(&b.fn_name),
                            format!(
                                "a cast in {} reads a {pf} through a {pt} pointer (strict-aliasing UB)",
                                b.fn_name
                            ),
                            Some(format!("memcpy into a {pt} value instead")),
                        ));
                    }
                }
                if to.trim() == "void *" && c.from_is_zero_literal {
                    diags.push(Diag::note(
                        "CARAT-I-001",
                        mod_name,
                        Some(&b.fn_name),
                        format!("NULL in {}: the C23 floor spells it nullptr", b.fn_name),
                        Some("nullptr".to_string()),
                    ));
                }
            }
        }
        for _nu in &b.null_macro_uses {
            diags.push(Diag::note(
                "CARAT-I-001",
                mod_name,
                Some(&b.fn_name),
                format!("NULL in {}: the C23 floor spells it nullptr", b.fn_name),
                Some("nullptr".to_string()),
            ));
        }

        // Member accesses
        for ma in &b.member_accesses {
            let fi = field_owner.get(&ma.record_id);
            let base_t = fi
                .map(|x| x.0.clone())
                .or_else(|| ma.record_name.clone())
                .unwrap_or_else(|| {
                    ma.base_type
                        .written
                        .replace("const", "")
                        .replace("volatile", "")
                        .replace("restrict", "")
                        .replace("struct", "")
                        .replace('*', "")
                        .trim()
                        .to_string()
                });
            let owner = fi.map(|x| x.1.clone()).unwrap_or_else(|| owner_of(&base_t, known));
            if base_t == "carat_untrusted_bytes" {
                let is_parser = fobj.as_ref().map(|f| f.has("carat:parser")).unwrap_or(false);
                if !is_parser && !b.file.ends_with("carat.h") {
                    diags.push(Diag::err(
                        "CARAT-LABEL-001",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "'{}' of an Untrusted value read in {}, which is not a parser",
                            ma.field, b.fn_name
                        ),
                        Some("move the read into a CARAT_PARSER function and pass its result".to_string()),
                    ));
                }
            } else if !owner.is_empty() && module_owner(&here, &b.file) != owner {
                diags.push(Diag::err(
                    "CARAT-PRIV-001",
                    mod_name,
                    Some(&b.fn_name),
                    format!(
                        "private field '{}' of {base_t} read in {} (module {here}); it belongs to {owner}",
                        ma.field, b.fn_name
                    ),
                    Some(format!("call {owner}'s observer instead")),
                ));
            }
        }

        // Inits & local vars
        for in_ in &b.inits {
            if !is_ptr(re, &in_.ty) {
                if let Some(t) = foreign_private(&in_.ty, &here, &b.file, in_.kind == "InitListExpr") {
                    let msg = if in_.kind == "ImplicitValueInitExpr" {
                        format!(
                            "a {} is zero-initialized implicitly in {}; only {} may construct it",
                            t.origin, b.fn_name, t.owner
                        )
                    } else {
                        format!(
                            "a {} is built by an initializer in {}; only {} may construct it",
                            t.origin, b.fn_name, t.owner
                        )
                    };
                    diags.push(Diag::err(
                        "CARAT-PRIV-002",
                        mod_name,
                        Some(&b.fn_name),
                        msg,
                        Some(format!("obtain it from {}'s constructor or grant", t.owner)),
                    ));
                }
            }
        }
        for lv in &b.local_vars {
            if lv.ty.is_volatile && !lv.ty.written.contains("sig_atomic_t") {
                diags.push(Diag::err(
                    "CARAT-CONC-003",
                    mod_name,
                    Some(&b.fn_name),
                    format!(
                        "'{}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads",
                        lv.name
                    ),
                    Some("_Atomic, a carat_scope join, or a lock".to_string()),
                ));
            }
            if lv.storage == "static" && !is_ptr(re, &lv.ty) {
                if let Some(t) = foreign_private(&lv.ty, &here, &b.file, false) {
                    diags.push(Diag::err(
                        "CARAT-PRIV-002",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "static/file-scope variable '{}' constructs {} without its constructor; only {} may construct it",
                            lv.name, t.origin, t.owner
                        ),
                        Some(format!("obtain it from {}'s constructor or grant at run time", t.owner)),
                    ));
                }
            }
        }

        if let Some(ff) = fn_fact {
            for cs in &ff.calls {
                if cs.realloc_self_assign {
                    diags.push(Diag::err(
                        "CARAT-MEM-001",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "p = realloc(p, n) in {}: when realloc fails it returns null and the block leaks",
                            b.fn_name
                        ),
                        Some("void *tmp = realloc(p, n); if (!tmp) return error; p = tmp;".to_string()),
                    ));
                }
                if cs.size_arg_has_nonconst_mul {
                    diags.push(Diag::err(
                        "CARAT-MEM-002",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "{}() in {} computes its size with an unchecked multiplication",
                            cs.callee, b.fn_name
                        ),
                        Some(format!(
                            "size_t bytes; if (ckd_mul(&bytes, count, sizeof *p)) return error; then {}(…bytes)",
                            cs.callee
                        )),
                    ));
                }
                if (cs.callee == "strlen" || cs.callee == "strcat") && cs.in_loop {
                    diags.push(Diag::note(
                        "CARAT-O-001",
                        mod_name,
                        Some(&b.fn_name),
                        format!(
                            "{}() inside a loop in {}: each pass rescans the string (quadratic)",
                            cs.callee, b.fn_name
                        ),
                        Some("compute the length once, or carry a str8".to_string()),
                    ));
                }
            }
        }
    }

    // Record-level C-POIRE checks
    for r in &doc.records {
        if !is_project_file(&r.decl_file) || ctx.is_dialect_header_path(&r.decl_file) {
            continue;
        }
        let here = module_name(&r.decl_file);
        for f in &r.fields {
            if f.ty.is_volatile && !f.ty.written.contains("sig_atomic_t") {
                diags.push(Diag::err(
                    "CARAT-CONC-003",
                    mod_name,
                    Some(&f.name),
                    format!(
                        "'{}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads",
                        f.name
                    ),
                    Some("_Atomic, a carat_scope join, or a lock".to_string()),
                ));
            }
            if r.decl_file.ends_with(".h")
                && re.long_re.is_match(&f.ty.written)
                && !re.long_long_re.is_match(&f.ty.written)
            {
                diags.push(Diag::note(
                    "CARAT-I-002",
                    mod_name,
                    Some(&f.name),
                    format!(
                        "'long' in the datum {}: 64 bits on LP64, 32 on Windows (LLP64)",
                        r.decl_file
                    ),
                    Some("int64_t, uint64_t or size_t".to_string()),
                ));
            }
            if r.tag == "union" {
                if let Some(t) = foreign_private(&f.ty, &here, &r.decl_file, false) {
                    let scope = r.enclosing_fn.as_deref().unwrap_or("(file scope)");
                    diags.push(Diag::err(
                        "CARAT-PRIV-005",
                        mod_name,
                        r.enclosing_fn.as_deref(),
                        format!(
                            "a union in {scope} overlays {}, which reads its private fields as another type",
                            t.origin
                        ),
                        Some(format!("no unions over {}'s private types", t.owner)),
                    ));
                }
            }
        }
    }

    // File-scope globals
    for g in &doc.globals {
        if !is_project_file(&g.file) || ctx.is_dialect_header_path(&g.file) {
            continue;
        }
        let here = module_name(&g.file);
        if g.ty.is_volatile && !g.ty.written.contains("sig_atomic_t") {
            diags.push(Diag::err(
                "CARAT-CONC-003",
                mod_name,
                Some(&g.name),
                format!(
                    "'{}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads",
                    g.name
                ),
                Some("_Atomic, a carat_scope join, or a lock".to_string()),
            ));
        }
        if !is_ptr(re, &g.ty) {
            if let Some(pt) = foreign_private(&g.ty, &here, &g.file, false) {
                diags.push(Diag::err(
                    "CARAT-PRIV-002",
                    mod_name,
                    Some(&g.name),
                    format!(
                        "static/file-scope variable '{}' constructs {} without its constructor; only {} may construct it",
                        g.name, pt.origin, pt.owner
                    ),
                    Some(format!("obtain it from {}'s constructor or grant at run time", pt.owner)),
                ));
            }
        }
        for in_ in &g.inits {
            if !is_ptr(re, &in_.ty) {
                if let Some(t) = foreign_private(&in_.ty, &here, &g.file, in_.kind == "InitListExpr") {
                    diags.push(Diag::err(
                        "CARAT-PRIV-002",
                        mod_name,
                        None,
                        format!(
                            "a {} is built by an initializer in (file scope); only {} may construct it",
                            t.origin, t.owner
                        ),
                        Some(format!("obtain it from {}'s constructor or grant", t.owner)),
                    ));
                }
            }
        }
        for c in &g.casts {
            if c.expr_kind != "ImplicitCastExpr" {
                let t = if is_ptr(re, &c.to) {
                    foreign_private(&c.to, &here, &g.file, false)
                } else {
                    None
                }
                .or_else(|| {
                    if is_ptr(re, &c.from) {
                        foreign_private(&c.from, &here, &g.file, false)
                    } else {
                        None
                    }
                });
                if let Some(t) = t {
                    diags.push(Diag::err(
                        "CARAT-PRIV-003",
                        mod_name,
                        None,
                        format!(
                            "a cast in (file scope) converts a pointer to {}, forging or laundering it",
                            t.origin
                        ),
                        Some(format!("no casts through {}'s private types", t.owner)),
                    ));
                }
            }
            if !cast_allowed(re, c) {
                diags.push(Diag::err(
                    "CARAT-ALLOW-002",
                    mod_name,
                    None,
                    format!(
                        "{} {} cast from '{}' to '{}' in (file scope) is outside the Carat subset",
                        if c.expr_kind == "ImplicitCastExpr" { "an implicit" } else { "a" },
                        c.cast_kind,
                        c.from.written,
                        c.to.written
                    ),
                    Some("memcpy into a value of the target type, or convert through the owning module's API".to_string()),
                ));
            }
        }
    }

    // Preprocessor & macro rules
    let first_inc_line = doc
        .preprocessor
        .includes
        .iter()
        .filter(|x| x.file == doc.file)
        .map(|x| x.line)
        .min()
        .unwrap_or(u64::MAX);
    for ftm in &doc.preprocessor.feature_test_macros {
        if ftm.file == doc.file && ftm.line > first_inc_line {
            diags.push(Diag::err(
                "CARAT-HDR-002",
                mod_name,
                None,
                format!(
                    "{}:{} defines a feature-test macro after an #include, where it has no effect",
                    ftm.file, ftm.line
                ),
                Some("move it above the first #include".to_string()),
            ));
        }
    }
    if let Some(ref hdr) = doc.header {
        if !ctx.is_dialect_header_path(hdr) {
            if !doc.preprocessor.include_guard {
                diags.push(Diag::err(
                    "CARAT-HDR-001",
                    mod_name,
                    None,
                    format!("{hdr} has no include guard"),
                    Some(format!(
                        "#ifndef {}_H / #define {}_H … #endif",
                        mod_name.to_uppercase(),
                        mod_name.to_uppercase()
                    )),
                ));
            }
            if doc.preprocessor.header_conditionals > 0 {
                diags.push(Diag::err(
                    "CARAT-HDR-003",
                    mod_name,
                    None,
                    format!(
                        "{hdr} compiles conditionally ({} #if): a datum must mean one thing under every flag",
                        doc.preprocessor.header_conditionals
                    ),
                    Some("move the variation into the habit".to_string()),
                ));
            }
        }
    }
    for m in &doc.macros {
        if !m.is_function_like {
            continue;
        }
        let body = m.body.trim();
        let plain = re.desig_re.replace_all(body, "");
        if m.file.ends_with(".h") && !ctx.is_dialect_header_path(&m.file) {
            let has_single_hash = {
                let bytes = body.as_bytes();
                let mut found = false;
                for i in 0..bytes.len() {
                    if bytes[i] == b'#'
                        && (i == 0 || bytes[i - 1] != b'#')
                        && (i + 1 >= bytes.len() || bytes[i + 1] != b'#')
                    {
                        let rest = body[i + 1..].trim_start();
                        if rest
                            .chars()
                            .next()
                            .map(|c| c.is_ascii_alphanumeric() || c == '_')
                            .unwrap_or(false)
                        {
                            found = true;
                            break;
                        }
                    }
                }
                found
            };
            let has_eq_assign = {
                let bytes = plain.as_bytes();
                let mut found = false;
                for i in 0..bytes.len() {
                    if bytes[i] == b'='
                        && (i == 0 || !matches!(bytes[i - 1], b'=' | b'!' | b'<' | b'>'))
                        && (i + 1 >= bytes.len() || bytes[i + 1] != b'=')
                    {
                        found = true;
                        break;
                    }
                }
                found
            };
            let why = if body.contains(';') {
                Some("a statement")
            } else if re.stmt_kw.is_match(body) {
                Some("control flow")
            } else if re.tok_paste.is_match(body) || has_single_hash {
                Some("token pasting or stringizing")
            } else if has_eq_assign || re.assign_op.is_match(&plain) {
                Some("an assignment")
            } else if !re.call_or_cl.is_match(body) {
                Some("neither a call nor a compound literal")
            } else {
                None
            };
            if let Some(why) = why {
                diags.push(Diag::err(
                    "CARAT-HDR-004",
                    mod_name,
                    Some(&m.name),
                    format!(
                        "datum macro {} expands to {why}: a datum macro may only expand to a call or a compound literal",
                        m.name
                    ),
                    Some("make it a static inline function in the datum, or move it into the habit".to_string()),
                ));
            }
        }
        if body.contains(';') && !re.do_while.is_match(body) {
            diags.push(Diag::err(
                "CARAT-MACRO-001",
                mod_name,
                Some(&m.name),
                format!(
                    "statement macro {} is not wrapped in do {{ … }} while (0): an unbraced if detaches its tail",
                    m.name
                ),
                Some(format!(
                    "#define {}({}) do {{ {}; }} while (0)  (or a static inline function)",
                    m.name,
                    m.params.join(","),
                    body.trim_end_matches(';').trim_end()
                )),
            ));
        } else if !body.contains(';') && !body.is_empty() && !(body.starts_with('(') && body.ends_with(')')) {
            diags.push(Diag::err(
                "CARAT-MACRO-001",
                mod_name,
                Some(&m.name),
                format!(
                    "expression macro {} is not parenthesized as a whole: precedence leaks out",
                    m.name
                ),
                Some(format!(
                    "#define {}({}) ({body})  (or a static inline function)",
                    m.name,
                    m.params.join(",")
                )),
            ));
        }
        for prm in &m.params {
            let pat = Regex::new(&format!(r"\b{}\b", regex::escape(prm))).unwrap();
            for mat in pat.find_iter(body) {
                let before = body[..mat.start()].trim_end();
                let after = body[mat.end()..].trim_start();
                let prev = before.chars().last().unwrap_or('\0');
                let next = after.chars().next().unwrap_or('\0');
                if prev == '#' || before.ends_with("##") || after.starts_with("##") {
                    continue;
                }
                if "(,".contains(prev) && "),".contains(next) {
                    continue;
                }
                if prev == '(' && next == '*' {
                    continue;
                }
                diags.push(Diag::err(
                    "CARAT-MACRO-001",
                    mod_name,
                    Some(&m.name),
                    format!("parameter '{prm}' of macro {} is used without parentheses", m.name),
                    Some(format!("write ({prm})")),
                ));
                break;
            }
        }
    }
}

#[derive(Deserialize)]
struct LedgerEntry {
    module: String,
    claim: String,
    grade: String,
    datum: Option<String>,
    habit: Option<String>,
}

fn grade_ix(g: &str) -> usize {
    match g {
        "refuted" => 0,
        "assumed" => 1,
        "checked" => 2,
        "proven" => 3,
        _ => 0,
    }
}

fn enforce_floors_with_ctx(ctx: &RequestCtx, p: &Program, diags: &mut Vec<Diag>) {
    let ledger_path = ctx.ledger_path.clone();
    let ledger: Vec<LedgerEntry> = if ledger_path.exists() {
        fs::read_to_string(&ledger_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for m in &p.modules {
        let Some(ref ef) = m.facts.claims.evidence_floor else {
            continue;
        };
        if m.header.is_none() {
            continue;
        }
        let dh = m.facts.datum.hash.as_deref();
        let hh = m.facts.habit_hash.as_str();
        let claims = claims_of(m);
        for kv in ef.split(',') {
            let Some((k, fl)) = kv.split_once('=') else {
                continue;
            };
            let kind = k.trim();
            let floor = fl.trim();
            for (ckind, cname, cstatus) in &claims {
                if *ckind != kind {
                    continue;
                }
                if *ckind == "law" && cstatus.as_deref() == Some("open") {
                    continue;
                }
                let entry = ledger
                    .iter()
                    .find(|x| x.module == m.name && x.claim == *cname);
                let Some(entry) = entry else {
                    diags.push(Diag::err(
                        "CARAT-EV-001",
                        &m.name,
                        Some(cname),
                        format!("claim '{cname}' has not been proved yet (floor {kind}={floor})"),
                        Some(format!("carat prove --only {}", m.name)),
                    ));
                    continue;
                };
                if entry.datum.as_deref() != dh || entry.habit.as_deref() != Some(hh) {
                    diags.push(Diag::err(
                        "CARAT-EV-002",
                        &m.name,
                        Some(cname),
                        format!(
                            "evidence for '{cname}' is stale (datum or habit changed since it ran)"
                        ),
                        Some(format!("carat prove --only {} --stale", m.name)),
                    ));
                    continue;
                }
                if grade_ix(&entry.grade) < grade_ix(floor) {
                    diags.push(Diag::err(
                        "CARAT-EV-001",
                        &m.name,
                        Some(cname),
                        format!("claim '{cname}' is {} (floor {kind}={floor})", entry.grade),
                        Some("strengthen the claim, add a generator, or adjust the floor with a signature".to_string()),
                    ));
                }
            }
        }
    }
}

pub fn check_program_with_ctx(ctx: &RequestCtx, facts: &[FactsDoc]) -> Vec<Diag> {
    let mut p = Program::new(facts.iter().cloned().map(facts_to_module).collect());
    let known = known_modules_of(&p, facts);
    let mut diags = Vec::new();
    let modules = p.modules.clone();
    for m in &modules {
        for f in &m.fns {
            check_fn(&mut p, f, &mut diags);
        }
    }
    let re = Regexes::new();
    for doc in facts {
        check_facts(ctx, &p, doc, &re, &known, &mut diags);
    }
    enforce_floors_with_ctx(ctx, &p, &mut diags);

    let mut seen = HashSet::new();
    let mut i = diags.len();
    while i > 0 {
        i -= 1;
        let d = &diags[i];
        let k = format!(
            "{}|{}|{}|{}",
            d.code,
            d.module,
            d.fn_name.as_deref().unwrap_or(""),
            d.message
        );
        if !seen.insert(k) {
            diags.remove(i);
        }
    }
    diags
}

pub fn run_check(args: &[String], json_out: bool) -> Result<i32, String> {
    let t0 = Instant::now();
    let (_opts, rest) = crate::config::activate("check", args)?;
    let ctx = RequestCtx::from_config(CaratConfig::get());
    let files = if rest.is_empty() {
        default_files()
    } else {
        rest
    };
    let facts = load_facts(&files)?;
    let diags = check_program_with_ctx(&ctx, &facts);
    let ms = t0.elapsed().as_millis();
    let errors = diags.iter().filter(|d| d.severity == "error").count();
    if json_out {
        for d in &diags {
            println!("{}", d.to_json_string());
        }
    } else {
        for d in &diags {
            let sev = if d.severity == "error" { "error" } else { "note " };
            let fns = d
                .fn_name
                .as_ref()
                .map(|s| format!("::{s}"))
                .unwrap_or_default();
            let patch = d
                .patch
                .as_ref()
                .map(|s| format!("\n      patch: {s}"))
                .unwrap_or_default();
            println!("{sev} {} {}{fns}: {}{patch}", d.code, d.module, d.message);
        }
        println!(
            "\n{} module(s), {errors} error(s), {} note(s), {ms} ms",
            files.len(),
            diags.len() - errors
        );
    }
    Ok(if errors > 0 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use crate::check::Diag;
    use super::{owner_of, stem_matches};
    use std::collections::BTreeSet;

    fn mods(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stem_boundary_is_strict() {
        assert!(stem_matches("foo_bar", "foo_bar"));
        assert!(stem_matches("foo_bar_t", "foo_bar"));
        assert!(stem_matches("foo_bar_get", "foo_bar"));
        assert!(!stem_matches("foo_barbaz_fn", "foo_bar"));
        assert!(!stem_matches("foo_barx", "foo_bar"));
        assert!(!stem_matches("foo", "foo_bar"));
        assert!(!stem_matches("foobar", "foo"));
        assert!(!stem_matches("anything", ""));
        // `foo` is a legitimate boundary parent of `foo_bar_t`; `owner_of`
        // settles that tie by preferring the longest known stem.
        assert!(stem_matches("foo_bar_t", "foo"));
    }

    #[test]
    fn owner_of_exact_stem() {
        let k = mods(&["foo"]);
        assert_eq!(owner_of("foo", &k), "foo");
    }

    #[test]
    fn owner_of_underscored_stem_and_prefix() {
        let k = mods(&["foo", "foo_bar"]);
        assert_eq!(owner_of("foo_bar", &k), "foo_bar");
        assert_eq!(owner_of("foo_bar_t", &k), "foo_bar");
        assert_eq!(owner_of("foo_bar_get", &k), "foo_bar");
    }

    #[test]
    fn owner_of_longest_stem_wins() {
        let k = mods(&["foo", "foo_bar", "foo_bar_baz"]);
        assert_eq!(owner_of("foo_bar_baz_qux", &k), "foo_bar_baz");
        assert_eq!(owner_of("foo_bar_qux", &k), "foo_bar");
        assert_eq!(owner_of("foo_qux", &k), "foo");
    }

    #[test]
    fn owner_of_does_not_match_a_non_boundary_prefix() {
        let k = mods(&["foo", "foo_bar"]);
        assert_eq!(owner_of("foo_barbaz_fn", &k), "foo");
        assert_eq!(owner_of("foo_barx", &k), "foo");
    }

    #[test]
    fn owner_of_keeps_runtime_identifiers_with_the_dialect() {
        let k = mods(&["foo", "carat"]);
        assert_eq!(owner_of("carat", &k), "carat");
        assert_eq!(owner_of("carat_cap_out", &k), "carat");
        assert_eq!(owner_of("carat_untrusted_bytes", &k), "carat");
    }

    #[test]
    fn owner_of_falls_back_to_the_first_segment() {
        let k = mods(&["foo"]);
        assert_eq!(owner_of("zzz_thing", &k), "zzz");
        assert_eq!(owner_of("plain", &k), "plain");
        assert_eq!(owner_of("plain", &BTreeSet::new()), "plain");
    }

    #[test]
    fn diag_omits_witness_when_none() {
        let d = Diag::err("CARAT-COST-001", "neg", Some("neg_alloc"), "boom".to_string(), None);
        let v: serde_json::Value = serde_json::from_str(&d.to_json_string()).unwrap();
        assert_eq!(v.get("schema").and_then(|x| x.as_str()), Some("carat.diagnostic/1"));
        assert_eq!(v.get("fn").and_then(|x| x.as_str()), Some("neg_alloc"));
        assert!(v.get("witness").is_none());
        assert!(v.get("patch").is_none());
    }

    #[test]
    fn diag_includes_witness_when_some() {
        let w = serde_json::json!({
            "inputs": {"n": 0},
            "orig": {"out": {"ret": 0}, "trap": "none"},
            "mut": {"out": null, "trap": "SIGSEGV"},
            "trap_class": "SIGSEGV",
        });
        let d = Diag::with_witness(
            "CARAT-SPEC-001",
            "bytebuf",
            Some("bytebuf_join"),
            "diverges".to_string(),
            None,
            w.clone(),
        );
        let v: serde_json::Value = serde_json::from_str(&d.to_json_string()).unwrap();
        assert_eq!(v.get("code").and_then(|x| x.as_str()), Some("CARAT-SPEC-001"));
        assert_eq!(v.get("severity").and_then(|x| x.as_str()), Some("error"));
        assert_eq!(v.get("witness"), Some(&w));
    }
}
