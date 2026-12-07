use crate::config::CaratConfig;
use crate::facts::extract_one;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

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
                let mut m = BTreeMap::new();
                for it in &doc.datum.items {
                    m.insert(it.key.clone(), it.hash.clone());
                }
                lock.insert(h.clone(), m);
            }
            let s = serde_json::to_string_pretty(&lock).map_err(|e| e.to_string())?;
            let lock_path = CaratConfig::get().lockfile_path.clone();
            fs::write(&lock_path, format!("{s}\n")).map_err(|e| e.to_string())?;
            println!("wrote {} ({} datums)", lock_path.display(), headers.len());
            Ok(0)
        }
        "diff" => {
            let text = fs::read_to_string(CaratConfig::get().lockfile_path.clone()).map_err(|e| e.to_string())?;
            let lock: HashMap<String, BTreeMap<String, String>> =
                serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let mut changed = 0usize;
            for (h, doc) in headers.iter().zip(docs.iter()) {
                let mut now = BTreeMap::new();
                for it in &doc.datum.items {
                    now.insert(it.key.clone(), it.hash.clone());
                }
                let empty = BTreeMap::new();
                let was = lock.get(h).unwrap_or(&empty);
                for (k, v) in &now {
                    match was.get(k) {
                        Some(old_v) if old_v == v => {}
                        Some(_) => {
                            changed += 1;
                            println!("changed  {h}  {k}");
                        }
                        None => {
                            changed += 1;
                            println!("added    {h}  {k}");
                        }
                    }
                }
                for k in was.keys() {
                    if !now.contains_key(k) {
                        changed += 1;
                        println!("removed  {h}  {k}");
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
