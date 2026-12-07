use crate::facts::{FactsDoc, FnFact, ParamFact};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

pub const INF: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Sequential = 0,
    Parallel = 1,
    Tasks = 2,
    Shared = 3,
    Atomic = 4,
}

impl Tier {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "sequential" => Some(Self::Sequential),
            "tasks" => Some(Self::Tasks),
            "parallel" => Some(Self::Parallel),
            "shared" => Some(Self::Shared),
            "atomic" => Some(Self::Atomic),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sequential => "sequential",
            Self::Tasks => "tasks",
            Self::Parallel => "parallel",
            Self::Shared => "shared",
            Self::Atomic => "atomic",
        }
    }
}

pub const COST_KINDS: [&str; 7] = ["copy", "alloc", "rc", "guard", "dispatch", "sync", "atomic"];

#[derive(Debug, Clone, Default)]
pub struct LibcEntry {
    pub alloc: Option<u64>,
    pub sync: Option<u64>,
    pub dispatch: Option<u64>,
    pub tier: Option<Tier>,
    pub sink: Option<&'static str>,
    pub trap: bool,
    pub raw_thread: bool,
    pub banned: Option<&'static str>,
}

fn strip_private_prefix(name: &str) -> &str {
    name.strip_prefix('\u{1}').unwrap_or(name)
}

fn libc_callee_alias(name: &str) -> &str {
    let name = strip_private_prefix(name);
    match name {
        "_write" | "__write" | "__write_nocancel" | "write_nocancel" => "write",
        _ => name,
    }
}

pub fn libc_lookup(name: &str) -> Option<LibcEntry> {
    let name = libc_callee_alias(name);
    let mut e = LibcEntry::default();
    match name {
        "gets" => e.banned = Some("a bounded read through a capability"),
        "strcpy" | "__strcpy_chk" => e.banned = Some("memcpy with a known length, or str8"),
        "strcat" | "__strcat_chk" => e.banned = Some("bytebuf_append"),
        "sprintf" | "__sprintf_chk" => e.banned = Some("snprintf"),
        "vsprintf" | "__vsprintf_chk" => e.banned = Some("vsnprintf"),
        "strncpy" | "__strncpy_chk" => e.banned = Some("memcpy with a known length"),
        "atoi" | "atol" | "atoll" => e.banned = Some("a parser fn returning a closed error"),
        "alloca" | "__builtin_alloca" => e.banned = Some("an arena"),
        "malloc" | "calloc" | "realloc" | "reallocf" | "aligned_alloc" | "posix_memalign"
        | "strdup" | "strndup" => e.alloc = Some(1),
        "free" | "memcmp" | "memchr" | "strlen" | "strnlen" | "strcmp" | "strncmp"
        | "snprintf" | "memcpy" | "memmove" | "memset" | "memset_explicit"
        | "__memcpy_chk" | "__memmove_chk" | "__memset_chk" | "__snprintf_chk"
        | "__sprintf_chk" | "__builtin___snprintf_chk" | "__builtin___sprintf_chk"
        | "__builtin_object_size" | "__strlen_chk" | "pthread_mutex_init" | "pthread_mutex_destroy"
        | "pthread_cond_init" | "pthread_cond_destroy" => {}
        // Compiler builtins for <stdatomic.h>: the IR carries the atomic
        // instruction itself (and its ordering), so the call costs nothing
        // extra and must never be read as a foreign function.
        "__atomic_thread_fence" | "__atomic_signal_fence" | "__c11_atomic_thread_fence" => {}
        "qsort" | "bsearch" => e.dispatch = Some(1),
        "pthread_mutex_lock"
        | "pthread_mutex_unlock"
        | "pthread_mutex_trylock"
        | "pthread_cond_wait"
        | "pthread_cond_signal"
        | "pthread_cond_broadcast" => {
            e.sync = Some(1);
            e.tier = Some(Tier::Shared);
        }
        "pthread_create" | "thrd_create" => {
            e.raw_thread = true;
            e.tier = Some(Tier::Atomic);
        }
        "pthread_join" => e.sync = Some(1),
        "fork" => {
            e.raw_thread = true;
            e.sink = Some("proc");
        }
        "abort" | "exit" | "_Exit" | "__assert_rtn" | "__assert_fail" => e.trap = true,
        "fopen" | "fclose" | "fread" | "fwrite" | "open" | "close" | "read" | "write"
        | "__write" | "_write" | "__write_nocancel" | "write_nocancel"
        | "remove" | "unlink" | "rename" | "opendir" => e.sink = Some("fs"),
        "__errno_location" | "__errno" | "__error" | "___error" => {}
        "printf" | "fprintf" | "puts" | "putchar" | "fputs" | "perror" => e.sink = Some("out"),
        "socket" | "connect" | "bind" | "listen" | "accept" | "getaddrinfo" => e.sink = Some("net"),
        "getenv" | "setenv" => e.sink = Some("env"),
        "system" | "popen" | "dlopen" => e.sink = Some("proc"),
        "time" | "clock_gettime" | "gettimeofday" => e.sink = Some("clock"),
        "rand" | "random" | "arc4random" => e.sink = Some("entropy"),
        _ => return None,
    }
    Some(e)
}

pub fn module_name(file: &str) -> String {
    let base = Path::new(file)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(file);
    let no_ext = base
        .strip_suffix(".c")
        .or_else(|| base.strip_suffix(".h"))
        .unwrap_or(base);
    no_ext.strip_suffix("_laws").unwrap_or(no_ext).to_string()
}

#[derive(Debug, Clone)]
pub struct Site {
    pub kind: String,
    pub fn_name: String,
    pub detail: String,
}

fn site(kind: &str, detail: String) -> Site {
    Site {
        kind: kind.to_string(),
        fn_name: String::new(),
        detail,
    }
}

#[derive(Debug, Clone)]
pub struct Fn {
    pub key: String,
    pub name: String,
    pub module: String,
    pub file: String,
    pub internal: bool,
    pub ann: Vec<String>,
    pub calls: Vec<String>,
    pub refs: Vec<String>,
    pub indirect: u64,
    pub atomics: u64,
    pub guards: u64,
    pub bulk: u64,
    pub asm: u64,
    pub dyn_stack: u64,
}

impl Fn {
    pub fn has(&self, a: &str) -> bool {
        self.ann.iter().any(|x| x == a)
    }

    pub fn ann_value(&self, prefix: &str) -> Option<&str> {
        self.ann
            .iter()
            .find(|x| x.starts_with(prefix))
            .map(|x| &x[prefix.len()..])
    }

    pub fn has_boundary_ann(&self) -> bool {
        self.ann
            .iter()
            .any(|a| a.starts_with("carat:lib:") || a.starts_with("carat:capability:"))
    }

    pub fn boundary(&self) -> bool {
        !self.internal && self.has_boundary_ann()
    }

    pub fn declared_cost(&self) -> Vec<(&'static str, u64)> {
        let mut out: Vec<(&'static str, u64)> = Vec::new();
        if let Some(rest) = self.ann_value("carat:cost:") {
            for kv in rest.split(',') {
                if let Some((k, v)) = kv.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    if let Some(&kind) = COST_KINDS.iter().find(|&&x| x == k) {
                        let val = if v == "unbounded" {
                            INF
                        } else {
                            v.parse::<u64>().unwrap_or(0)
                        };
                        if let Some(existing) = out.iter_mut().find(|(ek, _)| *ek == kind) {
                            existing.1 = val;
                        } else {
                            out.push((kind, val));
                        }
                    }
                }
            }
        }
        out
    }

    pub fn declared_uses(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        if let Some(spec) = self.ann_value("carat:uses:") {
            for s in spec.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
                set.insert(s.to_string());
            }
        }
        set.into_iter().collect()
    }
}

#[derive(Debug, Clone)]
pub struct Module {
    pub name: String,
    pub file: String,
    pub header: Option<String>,
    pub facts: FactsDoc,
    pub fns: Vec<Fn>,
}

pub fn facts_to_module(doc: FactsDoc) -> Module {
    let mut defined_fns: Vec<&FnFact> = doc.functions.iter().filter(|f| f.defined).collect();
    defined_fns.sort_by_key(|f| {
        f.body_range
            .as_ref()
            .map(|br| br.start_line)
            .unwrap_or(1_000_000_000)
    });
    let fns = defined_fns
        .into_iter()
        .map(|f| {
            let mut seen = HashSet::new();
            let calls: Vec<String> = f
                .calls
                .iter()
                .map(|c| libc_callee_alias(&c.callee).to_string())
                .filter(|c| seen.insert(c.clone()))
                .collect();
            Fn {
            key: f.key.clone(),
            name: f.name.clone(),
            module: doc.module.clone(),
            file: doc.file.clone(),
            internal: f.linkage == "internal",
            ann: f.annotations.clone(),
            calls,
            refs: f.fn_refs.clone(),
            indirect: f.indirect_calls,
            atomics: f.atomics,
            guards: f.trap_sites,
            bulk: f.variable_copies,
            asm: f.inline_asm,
            dyn_stack: f.dyn_stack_allocs,
        }
        })
        .collect();
    Module {
        name: doc.module.clone(),
        file: doc.file.clone(),
        header: doc.header.clone(),
        facts: doc,
        fns,
    }
}

#[derive(Debug, Clone)]
pub struct Measure {
    pub cost: [u64; 7],
    pub uses: Vec<String>,
    pub tier: Tier,
    pub bounded: bool,
    pub sinks: Vec<Site>,
    pub grants: Vec<Site>,
    pub raw: Vec<Site>,
    pub foreign: Vec<Site>,
    pub derivation: Vec<Site>,
    pub notes: Vec<String>,
    pub banned: Vec<Site>,
}

impl Measure {
    pub fn fresh() -> Self {
        Self {
            cost: [0; 7],
            uses: Vec::new(),
            tier: Tier::Sequential,
            bounded: true,
            sinks: Vec::new(),
            grants: Vec::new(),
            raw: Vec::new(),
            foreign: Vec::new(),
            derivation: Vec::new(),
            notes: Vec::new(),
            banned: Vec::new(),
        }
    }

    pub fn cost_of(&self, k: &str) -> u64 {
        let idx = COST_KINDS.iter().position(|&x| x == k).unwrap();
        self.cost[idx]
    }

    pub fn add_cost(&mut self, k: &str, v: u64) {
        let idx = COST_KINDS.iter().position(|&x| x == k).unwrap();
        self.cost[idx] = (self.cost[idx] + v).min(INF);
    }

    pub fn set_cost(&mut self, k: &str, v: u64) {
        let idx = COST_KINDS.iter().position(|&x| x == k).unwrap();
        self.cost[idx] = v;
    }

    pub fn add_use(&mut self, u: String) {
        if !self.uses.contains(&u) {
            self.uses.push(u);
        }
    }

    pub fn merge(&mut self, other: &Measure) {
        for i in 0..7 {
            self.cost[i] = (self.cost[i] + other.cost[i]).min(INF);
        }
        for u in &other.uses {
            self.add_use(u.clone());
        }
        if other.tier > self.tier {
            self.tier = other.tier;
        }
        self.bounded &= other.bounded;
        self.sinks.extend(other.sinks.iter().cloned());
        self.grants.extend(other.grants.iter().cloned());
        self.raw.extend(other.raw.iter().cloned());
        self.foreign.extend(other.foreign.iter().cloned());
        self.derivation.extend(other.derivation.iter().cloned());
        self.notes.extend(other.notes.iter().cloned());
        self.banned.extend(other.banned.iter().cloned());
    }
}

pub struct Program {
    pub modules: Vec<Module>,
    pub fns: HashMap<String, Fn>,
    pub by_name: HashMap<String, Vec<Fn>>,
    memo: HashMap<String, Measure>,
}

impl Program {
    pub fn new(modules: Vec<Module>) -> Self {
        let mut fns = HashMap::new();
        let mut by_name: HashMap<String, Vec<Fn>> = HashMap::new();
        for m in &modules {
            for f in &m.fns {
                fns.insert(f.key.clone(), f.clone());
                by_name.entry(f.name.clone()).or_default().push(f.clone());
            }
        }
        Self {
            modules,
            fns,
            by_name,
            memo: HashMap::new(),
        }
    }

    pub fn resolve(&self, from_module: &str, name: &str) -> Option<Fn> {
        let list = self.by_name.get(name)?;
        if let Some(local) = list.iter().find(|x| x.module == from_module) {
            return Some(local.clone());
        }
        list.iter().find(|x| !x.internal).cloned()
    }

    pub fn datum_of(&self, f: &Fn) -> Measure {
        let mut m = Measure::fresh();
        let dc = f.declared_cost();
        let is_cap = f.ann.iter().any(|a| a.starts_with("carat:capability:"));
        for &k in &COST_KINDS {
            let v = dc
                .iter()
                .find(|(ek, _)| *ek == k)
                .map(|(_, v)| *v)
                .unwrap_or(if is_cap || k == "rc" { 0 } else { INF });
            m.set_cost(k, v);
        }
        m.tier = f
            .ann_value("carat:lib:")
            .and_then(Tier::parse)
            .or_else(|| f.ann_value("carat:concurrency:").and_then(Tier::parse))
            .unwrap_or(if is_cap { Tier::Sequential } else { Tier::Tasks });
        if f.has("carat:total") && !dc.iter().any(|(ek, _)| *ek == "guard") {
            m.set_cost("guard", 0);
        }
        // A callee below Tier::Atomic cannot perform an atomic operation, so
        // its datum guarantees atomic=0 the way CARAT_TOTAL guarantees
        // guard=0. A callee at Tier::Atomic without an explicit `atomic=`
        // keeps the unbounded default: that ceiling is its call to make.
        if m.tier < Tier::Atomic && !dc.iter().any(|(ek, _)| *ek == "atomic") {
            m.set_cost("atomic", 0);
        }
        if let Some(cap) = f.ann_value("carat:capability:") {
            if cap == "grant" {
                m.grants.push(Site {
                    kind: "grant".to_string(),
                    fn_name: f.name.clone(),
                    detail: "grant".to_string(),
                });
            } else if !cap.is_empty() {
                m.add_use(cap.to_string());
            }
        }
        for u in f.declared_uses() {
            m.add_use(u);
        }
        m.bounded = f.has("carat:stack:bounded") || f.boundary();
        for &k in &COST_KINDS {
            let v = m.cost_of(k);
            if v > 0 {
                let vs = if v >= INF {
                    "unbounded".to_string()
                } else {
                    v.to_string()
                };
                m.derivation
                    .push(site(k, format!("datum of {}: {k}={vs}", f.name)));
            }
        }
        m
    }

    pub fn measure(&mut self, f: &Fn, stack: &[String]) -> Measure {
        if stack.is_empty() {
            if let Some(hit) = self.memo.get(&f.key) {
                return hit.clone();
            }
        }
        let mut m = Measure::fresh();
        if f.guards > 0 {
            m.add_cost("guard", f.guards);
            m.derivation.push(site(
                "guard",
                format!("{} trap site(s) in {}", f.guards, f.name),
            ));
        }
        if f.indirect > 0 {
            m.add_cost("dispatch", f.indirect);
            m.derivation.push(site(
                "dispatch",
                format!("{} indirect call(s) in {}", f.indirect, f.name),
            ));
        }
        if f.bulk > 0 {
            m.add_cost("copy", f.bulk);
            m.derivation.push(site(
                "copy",
                format!("{} variable-length memcpy in {}", f.bulk, f.name),
            ));
        }
        if f.atomics > 0 {
            m.add_cost("atomic", f.atomics);
            m.tier = Tier::Atomic;
            m.derivation.push(site(
                "atomic",
                format!("{} atomic op(s) in {}", f.atomics, f.name),
            ));
        }
        if f.asm > 0 {
            m.foreign
                .push(site("asm", format!("inline asm in {}", f.name)));
        }
        if f.dyn_stack > 0 {
            m.banned.push(site(
                "stack",
                format!("a stack allocation of run-time size in {}; use an arena", f.name),
            ));
        }
        if f.indirect > 0 {
            m.bounded = false;
        }
        let mut all_edges: Vec<String> = f.calls.clone();
        for r in &f.refs {
            if self.resolve(&f.module, r).is_some() || libc_lookup(r).is_some() {
                all_edges.push(r.clone());
            }
        }
        let mut next_stack = stack.to_vec();
        next_stack.push(f.key.clone());

        for c in all_edges {
            if let Some(callee) = self.resolve(&f.module, &c) {
                if stack.contains(&callee.key) || callee.key == f.key {
                    m.bounded = false;
                    m.notes
                        .push(format!("call cycle through {}", callee.name));
                    continue;
                }
                if callee.module != f.module || callee.boundary() {
                    let dm = self.datum_of(&callee);
                    m.merge(&dm);
                } else {
                    let cm = self.measure(&callee, &next_stack);
                    m.merge(&cm);
                }
                continue;
            }
            if c.starts_with("__builtin_") && libc_lookup(&c).is_none() {
                continue;
            }
            let Some(lib) = libc_lookup(&c) else {
                m.foreign.push(site(
                    "ffi",
                    format!("{c} has no datum (no entry in the libc types table)"),
                ));
                for &k in &COST_KINDS {
                    if k != "rc" {
                        m.set_cost(k, INF);
                    }
                }
                continue;
            };
            if let Some(a) = lib.alloc {
                m.add_cost("alloc", a);
                m.derivation.push(site("alloc", format!("{c}() in {}", f.name)));
            }
            if let Some(s) = lib.sync {
                m.add_cost("sync", s);
                m.derivation.push(site("sync", format!("{c}() in {}", f.name)));
            }
            if let Some(d) = lib.dispatch {
                m.add_cost("dispatch", d);
                m.bounded = false;
                m.derivation
                    .push(site("dispatch", format!("{c}() in {}", f.name)));
            }
            if let Some(t) = lib.tier {
                if t > m.tier {
                    m.tier = t;
                }
            }
            if let Some(sk) = lib.sink {
                m.sinks.push(site(sk, format!("{c}() in {}", f.name)));
            }
            if lib.trap {
                m.add_cost("guard", 1);
                m.derivation.push(site("guard", format!("{c}() in {}", f.name)));
            }
            if lib.raw_thread {
                m.raw.push(site("thread", format!("{c}() in {}", f.name)));
            }
            if let Some(b) = lib.banned {
                if !(c == "__builtin_alloca" && f.dyn_stack > 0) {
                    m.banned
                        .push(site("banned", format!("{c}() in {}; use {b}", f.name)));
                }
            }
        }
        if stack.is_empty() {
            self.memo.insert(f.key.clone(), m.clone());
        }
        m
    }
}

pub fn fn_params_from_facts(facts: &FactsDoc, fname: &str) -> Vec<(String, String)> {
    let Some(f) = facts.functions.iter().find(|x| x.name == fname) else {
        return Vec::new();
    };
    f.params
        .iter()
        .map(|p: &ParamFact| {
            let ty = if let Some(ref al) = p.array_len {
                format!("{}[{al}]", p.ty.written.trim().trim_end_matches('*').trim())
            } else {
                p.ty.written.clone()
            };
            (p.name.clone(), ty)
        })
        .collect()
}

pub fn fn_ret_from_facts(facts: &FactsDoc, fname: &str) -> String {
    facts
        .functions
        .iter()
        .find(|x| x.name == fname)
        .map(|x| x.return_type.written.clone())
        .unwrap_or_else(|| "void".to_string())
}

pub fn claims_of(m: &Module) -> Vec<(&'static str, String, Option<String>)> {
    let mut out = Vec::new();
    for l in &m.facts.claims.laws {
        out.push(("law", l.name.clone(), Some(l.status.clone())));
    }
    for inv in &m.facts.claims.invariants {
        out.push(("invariant", format!("{inv}:establish"), None));
        out.push(("invariant", format!("{inv}:preserve"), None));
    }
    for t in &m.facts.claims.totals {
        out.push(("total", t.clone(), None));
    }
    out
}

pub fn is_foreign_fn_name(name: &str) -> bool {
    // Check if name is in LIBC or unknown external function
    let _ = name;
    true
}

pub fn slices_from_facts(facts_list: &[FactsDoc]) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    for doc in facts_list {
        for r in &doc.records {
            if r.fields.len() != 2 {
                continue;
            }
            let f0 = &r.fields[0];
            let f1 = &r.fields[1];
            let w0 = f0.ty.written.trim();
            let is_const_u8_ptr = w0.starts_with("const")
                && w0.ends_with('*')
                && w0[5..w0.len() - 1].trim() == "uint8_t";
            if is_const_u8_ptr && f1.ty.written.trim() == "size_t" {
                let mut names = Vec::new();
                if let Some(ref n) = r.name {
                    names.push(n.clone());
                }
                if let Some(ref tns) = r.typedef_names {
                    names.extend(tns.iter().cloned());
                }
                for nm in names {
                    out.insert(nm, (f0.name.clone(), f1.name.clone()));
                }
            }
        }
    }
    out
}

pub fn structs_from_facts(facts_list: &[FactsDoc]) -> HashMap<String, Vec<(String, String, Option<String>)>> {
    let mut out = HashMap::new();
    for doc in facts_list {
        for r in &doc.records {
            if r.tag != "struct" {
                continue;
            }
            let fs: Vec<(String, String, Option<String>)> = r
                .fields
                .iter()
                .map(|f| (f.ty.written.clone(), f.name.clone(), f.array_len.clone()))
                .collect();
            let mut names = Vec::new();
            if let Some(ref n) = r.name {
                names.push(n.clone());
            }
            if let Some(ref tns) = r.typedef_names {
                names.extend(tns.iter().cloned());
            }
            for nm in names {
                out.insert(nm, fs.clone());
            }
        }
    }
    out
}

pub fn default_files() -> Vec<String> {
    let mut out = Vec::new();
    for d in ["src", "examples"] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for ent in rd.flatten() {
                if let Some(name) = ent.file_name().to_str() {
                    if name.ends_with(".c") {
                        out.push(format!("{d}/{name}"));
                    }
                }
            }
        }
    }
    out.sort();
    out
}

pub fn format_bound(n: u64) -> String {
    if n >= INF {
        "unbounded".to_string()
    } else {
        n.to_string()
    }
}

pub fn _unused_guard_set(_s: &HashSet<String>) {}

#[cfg(test)]
mod tests {
    use super::{FactsDoc, Fn, Measure, Program, Tier, COST_KINDS};
    use crate::facts::{AtomicOpFact, FnFact};

    fn fn_with(name: &str, ann: &[&str], atomics: u64) -> Fn {
        Fn {
            key: format!("FunctionDecl:{name}"),
            name: name.to_string(),
            module: "foo".to_string(),
            file: "foo.c".to_string(),
            internal: false,
            ann: ann.iter().map(|s| s.to_string()).collect(),
            calls: Vec::new(),
            refs: Vec::new(),
            indirect: 0,
            atomics,
            guards: 0,
            bulk: 0,
            asm: 0,
            dyn_stack: 0,
        }
    }

    fn program(fns: Vec<Fn>) -> Program {
        // datum_of only reads Fn, so an empty module list is enough here.
        let _ = fns;
        Program::new(Vec::new())
    }

    #[test]
    fn atomic_is_a_cost_kind_of_its_own() {
        assert_eq!(COST_KINDS.len(), 7);
        assert_eq!(COST_KINDS[5], "sync");
        assert_eq!(COST_KINDS[6], "atomic");
        let m = Measure::fresh();
        assert_eq!(m.cost.len(), 7);
        assert_eq!(m.cost_of("atomic"), 0);
        assert_eq!(m.cost_of("sync"), 0);
    }

    #[test]
    fn atomic_ops_are_additive_on_their_own_axis() {
        let mut m = Measure::fresh();
        m.add_cost("atomic", 2);
        m.add_cost("sync", 1);
        assert_eq!(m.cost_of("atomic"), 2);
        assert_eq!(m.cost_of("sync"), 1);
        let mut other = Measure::fresh();
        other.add_cost("atomic", 3);
        m.merge(&other);
        assert_eq!(m.cost_of("atomic"), 5);
        assert_eq!(m.cost_of("sync"), 1);
    }

    #[test]
    fn a_sequential_datum_implies_atomic_zero() {
        let p = program(Vec::new());
        let f = fn_with(
            "foo_read",
            &["carat:cost:alloc=0,copy=0,dispatch=0,sync=0", "carat:concurrency:sequential"],
            0,
        );
        let d = p.datum_of(&f);
        assert_eq!(d.cost_of("atomic"), 0);
        assert_eq!(d.tier, Tier::Sequential);
    }

    #[test]
    fn a_tasks_datum_implies_atomic_zero() {
        let p = program(Vec::new());
        let f = fn_with("foo_read", &["carat:cost:alloc=0,copy=0,dispatch=0,sync=0"], 0);
        let d = p.datum_of(&f);
        // Default tier is tasks, which is still below atomic.
        assert_eq!(d.tier, Tier::Tasks);
        assert_eq!(d.cost_of("atomic"), 0);
    }

    #[test]
    fn an_atomic_datum_without_a_ceiling_stays_unbounded() {
        let p = program(Vec::new());
        let f = fn_with("foo_publish", &["carat:concurrency:atomic"], 1);
        let d = p.datum_of(&f);
        assert_eq!(d.tier, Tier::Atomic);
        assert_eq!(d.cost_of("atomic"), super::INF);
    }

    #[test]
    fn an_explicit_atomic_ceiling_wins_over_the_implication() {
        let p = program(Vec::new());
        let f = fn_with(
            "foo_publish",
            &["carat:cost:atomic=2", "carat:concurrency:sequential"],
            1,
        );
        let d = p.datum_of(&f);
        assert_eq!(d.cost_of("atomic"), 2);
    }

    #[test]
    fn a_total_datum_still_implies_guard_zero() {
        let p = program(Vec::new());
        let f = fn_with("foo_read", &["carat:total", "carat:concurrency:sequential"], 0);
        let d = p.datum_of(&f);
        assert_eq!(d.cost_of("guard"), 0);
        assert_eq!(d.cost_of("atomic"), 0);
    }

    #[test]
    fn atomic_op_facts_round_trip_through_serde() {
        let json = r#"{"op":"cmpxchg","ordering":"acq_rel","failure_ordering":"acquire"}"#;
        let op: AtomicOpFact = serde_json::from_str(json).unwrap();
        assert_eq!(op.op, "cmpxchg");
        assert_eq!(op.ordering, "acq_rel");
        assert_eq!(op.failure_ordering.as_deref(), Some("acquire"));
        let plain: AtomicOpFact =
            serde_json::from_str(r#"{"op":"load","ordering":"acquire","failure_ordering":null}"#).unwrap();
        assert_eq!(plain.failure_ordering, None);
        // A function fact without atomic_ops (an old facts file) still loads.
        let fact: FnFact = serde_json::from_str(
            r#"{"name":"f","key":"FunctionDecl:f","linkage":"external","defined":true,"file":"f.c",
                "annotations":[],"return_type":{"written":"void","canonical":"void"},
                "params":[],"calls":[],"fn_refs":[],"indirect_calls":0,"atomics":0,
                "trap_sites":0,"variable_copies":0,"inline_asm":0,"dyn_stack_allocs":0,
                "complexity":1,"body_range":null}"#,
        )
        .unwrap();
        assert!(fact.atomic_ops.is_empty());
        let _ = std::mem::size_of::<FactsDoc>();
    }
}
