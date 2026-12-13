use crate::config::CaratConfig;
use crate::facts::{extract_one, FactsDoc};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

/// Canonical datum hash over `BTreeMap`-sorted `(key, hash)` pairs.
///
/// Byte-identical to `extractor/carat_extract.cpp` (`sha256_hex16` over
/// `[["<k>","<h>"],...]`, first eight digest bytes, lowercase hex).
pub fn canonical_hash(items: &BTreeMap<String, String>) -> String {
    let mut buf = String::from("[");
    let mut first = true;
    for (k, h) in items {
        if !first {
            buf.push(',');
        }
        first = false;
        buf.push_str("[\"");
        buf.push_str(k);
        buf.push_str("\",\"");
        buf.push_str(h);
        buf.push_str("\"]");
    }
    buf.push(']');
    sha256_hex16(&buf)
}

fn sha256_hex16(data: &str) -> String {
    let digest = Sha256::digest(data.as_bytes());
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn lock_items(facts: &FactsDoc) -> BTreeMap<String, String> {
    facts
        .datum
        .items
        .iter()
        .map(|it| (it.key.clone(), it.hash.clone()))
        .collect()
}

pub fn missing_header(header: &str, lockfile: &str) -> String {
    format!("datum header '{header}' has no entry in {lockfile}")
}

/// Fail-closed datum verification shared by `carat datum diff` and
/// `carat emit-rust`. The lock lookup key is exclusively `facts.datum.header`.
pub fn verify_lock(
    facts: &FactsDoc,
    lock: &HashMap<String, BTreeMap<String, String>>,
    lockfile: &str,
) -> Result<(), String> {
    let header = facts.datum.header.as_deref().ok_or_else(|| {
        format!(
            "module '{}' has no datum header; cannot verify {lockfile}",
            facts.module
        )
    })?;
    let Some(was) = lock.get(header) else {
        return Err(missing_header(header, lockfile));
    };
    let now = lock_items(facts);
    for (key, hash) in &now {
        match was.get(key) {
            Some(old) if old == hash => {}
            Some(old) => {
                return Err(format!(
                    "datum item '{key}' changed for {header} ({old} -> {hash}); re-lock and sign"
                ))
            }
            None => {
                return Err(format!(
                    "datum item '{key}' is new for {header}; re-lock and sign"
                ))
            }
        }
    }
    for key in was.keys() {
        if !now.contains_key(key) {
            return Err(format!(
                "datum item '{key}' was removed from {header}; re-lock and sign"
            ));
        }
    }
    let canonical = canonical_hash(&now);
    match facts.datum.hash.as_deref() {
        Some(hash) if hash == canonical => Ok(()),
        Some(hash) => Err(format!(
            "datum hash mismatch for {header}: facts say {hash}, items hash to {canonical}"
        )),
        None => Err(format!("facts for {header} carry no datum hash")),
    }
}

pub fn run_datum(sub: &str, hs: &[String]) -> Result<i32, String> {
    let mut headers: Vec<String> = if hs.is_empty() {
        let mut out = Vec::new();
        for ent in fs::read_dir("examples").map_err(|e| e.to_string())?.flatten() {
            if let Some(name) = ent.file_name().to_str() {
                if name.ends_with(".h") {
                    out.push(format!("examples/{name}"));
                }
            }
        }
        out.sort();
        out
    } else {
        hs.to_vec()
    };
    headers.retain(|h| Path::new(h).exists() || !hs.is_empty());

    let mut docs = Vec::with_capacity(headers.len());
    for h in &headers {
        docs.push(extract_one(h, true)?);
    }

    match sub {
        "items" => {
            for (h, doc) in headers.iter().zip(docs.iter()) {
                for it in &doc.datum.items {
                    println!("{}  {h}  {}", it.hash, it.key);
                }
            }
            Ok(0)
        }
        "hash" => {
            for (h, doc) in headers.iter().zip(docs.iter()) {
                let hash = doc.datum.hash.as_deref().unwrap_or("null");
                println!("{hash}  {h}");
            }
            Ok(0)
        }
        "lock" => {
            let mut lock: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
            for (h, doc) in headers.iter().zip(docs.iter()) {
                lock.insert(h.clone(), lock_items(doc));
            }
            let s = serde_json::to_string_pretty(&lock).map_err(|e| e.to_string())?;
            let lock_path = CaratConfig::get().lockfile_path.clone();
            fs::write(&lock_path, format!("{s}\n")).map_err(|e| e.to_string())?;
            println!("wrote {} ({} datums)", lock_path.display(), headers.len());
            Ok(0)
        }
        "diff" => {
            let lock_path = CaratConfig::get().lockfile_path.clone();
            let label = lock_path.display().to_string();
            let text = fs::read_to_string(&lock_path).map_err(|e| e.to_string())?;
            let lock: HashMap<String, BTreeMap<String, String>> =
                serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let mut changed = 0usize;
            for (h, doc) in headers.iter().zip(docs.iter()) {
                let header = doc.datum.header.clone().unwrap_or_else(|| h.clone());
                let now = lock_items(doc);
                let Some(was) = lock.get(&header) else {
                    changed += 1;
                    println!("{}", missing_header(&header, &label));
                    continue;
                };
                for (k, v) in &now {
                    match was.get(k) {
                        Some(old_v) if old_v == v => {}
                        Some(_) => {
                            changed += 1;
                            println!("changed  {header}  {k}");
                        }
                        None => {
                            changed += 1;
                            println!("added    {header}  {k}");
                        }
                    }
                }
                for k in was.keys() {
                    if !now.contains_key(k) {
                        changed += 1;
                        println!("removed  {header}  {k}");
                    }
                }
            }
            if changed > 0 {
                println!("{changed} datum item(s) need a signature");
                Ok(1)
            } else {
                println!("no datum change: nothing to sign");
                Ok(0)
            }
        }
        _ => {
            eprintln!("unknown datum subcommand: {sub}");
            Ok(2)
        }
    }
}
