//! `carat-ffi`: zero-dependency helpers for consuming Carat datum bundles.
//!
//! A Carat datum bundle (a `buildDatum` output) ships the static archive
//! `lib/lib<name>.a`, the generated Rust bindings `share/carat/<name>.rs`, the
//! extracted facts `share/carat/<name>.facts.json`, and the pinned
//! `share/carat/datum.lock`. This crate verifies those artifacts and links them
//! from a `build.rs` using only `core` and `std`: there is no JSON parser (the
//! lockfile check is a full-file byte comparison) and no second SHA-256
//! implementation (the datum hash is read from the generated Rust and pinned at
//! compile time by [`assert_datum_hash!`]).

use std::path::{Path, PathBuf};

/// The verified location and pinned hash of one datum bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    /// The bundle's `lib` directory, holding `lib<name>.a`.
    pub lib_dir: PathBuf,
    /// The bundle's generated Rust bindings, `share/carat/<name>.rs`.
    pub rs_path: PathBuf,
    /// The pinned 16-hex datum hash read from the generated bindings.
    pub datum_hash: String,
}

/// Assert at compile time that a generated datum hash matches `$expected`.
///
/// Expands to a `const` item, so it may be used at item scope or inside a
/// block. Both operands must be `&str`; any mismatch fails the build with a
/// `carat datum hash …` panic at const-evaluation time. Only `::core` paths are
/// used, so the expansion is edition-agnostic (2021 and 2024).
#[macro_export]
macro_rules! assert_datum_hash {
    ($actual:expr, $expected:expr) => {
        const _: () = {
            let actual: &::core::primitive::str = $actual;
            let expected: &::core::primitive::str = $expected;
            let actual_bytes: &[::core::primitive::u8] = actual.as_bytes();
            let expected_bytes: &[::core::primitive::u8] = expected.as_bytes();
            if actual_bytes.len() != expected_bytes.len() {
                panic!("carat datum hash length mismatch");
            }
            let mut i: ::core::primitive::usize = 0;
            while i < actual_bytes.len() {
                if actual_bytes[i] != expected_bytes[i] {
                    panic!("carat datum hash mismatch");
                }
                i += 1;
            }
        };
    };
}

const DATUM_HASH_PREFIX: &str = "pub const DATUM_HASH: &str = \"";

/// Verify one datum bundle and return its linked location and pinned hash.
///
/// Requires `bundle_dir/lib/lib<name>.a`, `bundle_dir/share/carat/<name>.rs`,
/// and `bundle_dir/share/carat/datum.lock` to exist as regular files. When
/// `lock_path` is `Some`, the bundle lockfile must equal it byte-for-byte.
pub fn verify_bundle(
    bundle_dir: &Path,
    name: &str,
    lock_path: Option<&Path>,
) -> Result<BundleInfo, String> {
    check_name(name)?;

    let lib_dir = bundle_dir.join("lib");
    let lib_path = lib_dir.join(format!("lib{name}.a"));
    let share_dir = bundle_dir.join("share").join("carat");
    let rs_path = share_dir.join(format!("{name}.rs"));
    let bundle_lock = share_dir.join("datum.lock");

    require_regular_file(&lib_path, "static library")?;
    require_regular_file(&rs_path, "generated Rust bindings")?;
    require_regular_file(&bundle_lock, "datum lockfile")?;

    if let Some(expected_lock) = lock_path {
        let expected = std::fs::read(expected_lock).map_err(|e| {
            format!(
                "carat-ffi: cannot read expected lockfile {}: {e}",
                expected_lock.display()
            )
        })?;
        let actual = std::fs::read(&bundle_lock).map_err(|e| {
            format!(
                "carat-ffi: cannot read bundle lockfile {}: {e}",
                bundle_lock.display()
            )
        })?;
        if expected != actual {
            return Err(format!(
                "carat-ffi: datum lockfile drift: {} does not match {} byte-for-byte; \
                 re-run `carat datum diff` and re-lock",
                bundle_lock.display(),
                expected_lock.display()
            ));
        }
    }

    let rs_text = std::fs::read_to_string(&rs_path).map_err(|e| {
        format!(
            "carat-ffi: cannot read generated Rust bindings {}: {e}",
            rs_path.display()
        )
    })?;
    let datum_hash = parse_datum_hash(&rs_text).ok_or_else(|| {
        format!(
            "carat-ffi: {} has no valid `pub const DATUM_HASH: &str = \"<16 lowercase hex>\";` line",
            rs_path.display()
        )
    })?;

    Ok(BundleInfo {
        lib_dir,
        rs_path,
        datum_hash,
    })
}

/// `build.rs` helper: verify a datum bundle, copy its Rust bindings into
/// `$OUT_DIR`, and emit the `cargo:` directives that link the static archive.
///
/// Reads the bundle directory from `env_var` and `OUT_DIR` from the
/// environment, panicking with an actionable message when either is missing or
/// when the bundle fails verification.
pub fn link_datum(env_var: &str, name: &str, lock_path: Option<&Path>) -> BundleInfo {
    println!("cargo:rerun-if-env-changed={env_var}");

    let bundle_dir = match std::env::var(env_var) {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => panic!(
            "carat-ffi: environment variable {env_var} is not set; \
             point it at a carat buildDatum output directory"
        ),
    };
    let out_dir = match std::env::var("OUT_DIR") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => panic!("carat-ffi: OUT_DIR is not set; link_datum must be called from a build script"),
    };

    let info = match verify_bundle(&bundle_dir, name, lock_path) {
        Ok(info) => info,
        Err(message) => panic!("{message}"),
    };

    let dest = out_dir.join(format!("{name}.rs"));
    if let Err(e) = std::fs::copy(&info.rs_path, &dest) {
        panic!(
            "carat-ffi: cannot copy {} to {}: {e}",
            info.rs_path.display(),
            dest.display()
        );
    }

    println!("cargo:rerun-if-changed={}", info.rs_path.display());
    println!(
        "cargo:rerun-if-changed={}",
        info.lib_dir.join(format!("lib{name}.a")).display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        bundle_dir.join("share").join("carat").join("datum.lock").display()
    );
    if let Some(lock) = lock_path {
        println!("cargo:rerun-if-changed={}", lock.display());
    }
    println!("cargo:rustc-link-search=native={}", info.lib_dir.display());
    println!("cargo:rustc-link-lib=static={name}");

    info
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("carat-ffi: datum name must not be empty".to_string());
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(format!(
            "carat-ffi: datum name '{name}' must be a bare file stem \
             without path separators or '..'"
        ));
    }
    Ok(())
}

fn require_regular_file(path: &Path, kind: &str) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| {
        format!(
            "carat-ffi: cannot read {kind} {}: {e}; is this a carat buildDatum output?",
            path.display()
        )
    })?;
    if !meta.is_file() {
        return Err(format!(
            "carat-ffi: {kind} {} is not a regular file",
            path.display()
        ));
    }
    Ok(())
}

fn parse_datum_hash(rs_text: &str) -> Option<String> {
    for line in rs_text.lines() {
        let line = line.trim_start();
        let rest = match line.strip_prefix(DATUM_HASH_PREFIX) {
            Some(rest) => rest,
            None => continue,
        };
        let end = rest.find('"')?;
        let hash = &rest[..end];
        if hash.len() != 16 {
            return None;
        }
        if !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        return Some(hash.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SPSC_HASH: &str = "c56c58b69c49224e";

    // Item-scope expansion: the macro yields a standalone `const` item.
    assert_datum_hash!(SPSC_HASH, "c56c58b69c49224e");

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "carat-ffi-test-{}-{seq}-{tag}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create temporary directory");
            TempDir { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_bundle(root: &Path, name: &str, datum_hash: &str, lock: &[u8]) {
        let share = root.join("share").join("carat");
        std::fs::create_dir_all(root.join("lib")).expect("create lib dir");
        std::fs::create_dir_all(&share).expect("create share dir");
        std::fs::write(root.join("lib").join(format!("lib{name}.a")), b"!<arch>\n")
            .expect("write archive");
        std::fs::write(
            share.join(format!("{name}.rs")),
            format!(
                "pub const MODULE: &str = \"{name}\";\n\
                 pub const DATUM_HASH: &str = \"{datum_hash}\";\n"
            ),
        )
        .expect("write bindings");
        std::fs::write(share.join("datum.lock"), lock).expect("write lockfile");
    }

    #[test]
    fn assert_datum_hash_accepts_a_matching_hash_in_a_block() {
        const ACTUAL: &str = SPSC_HASH;
        assert_datum_hash!(ACTUAL, "c56c58b69c49224e");
    }

    #[test]
    fn verify_bundle_accepts_a_complete_bundle() {
        let root = TempDir::new("happy");
        let lock = b"{\"examples/spsc_ring.h\":{}}\n";
        write_bundle(root.path(), "spsc_ring", SPSC_HASH, lock);
        let expected_lock = root.path().join("expected.lock");
        std::fs::write(&expected_lock, lock).expect("write expected lock");

        let info = verify_bundle(root.path(), "spsc_ring", Some(&expected_lock)).expect("verify");
        assert_eq!(info.datum_hash, SPSC_HASH);
        assert_eq!(info.lib_dir, root.path().join("lib"));
        assert_eq!(
            info.rs_path,
            root.path().join("share").join("carat").join("spsc_ring.rs")
        );

        let unlocked =
            verify_bundle(root.path(), "spsc_ring", None).expect("verify without lockfile");
        assert_eq!(unlocked.datum_hash, SPSC_HASH);
    }

    #[test]
    fn verify_bundle_rejects_a_missing_artifact() {
        let root = TempDir::new("missing");
        write_bundle(root.path(), "spsc_ring", SPSC_HASH, b"{}\n");
        std::fs::remove_file(root.path().join("lib").join("libspsc_ring.a"))
            .expect("remove archive");
        let err = verify_bundle(root.path(), "spsc_ring", None).expect_err("missing archive");
        assert!(err.contains("static library"), "{err}");
    }

    #[test]
    fn verify_bundle_rejects_a_drifted_lockfile() {
        let root = TempDir::new("drift");
        write_bundle(root.path(), "spsc_ring", SPSC_HASH, b"{\"a\":{}}\n");
        let drifted = root.path().join("drifted.lock");
        std::fs::write(&drifted, b"{\"a\":{},}\n").expect("write drifted lock");
        let err =
            verify_bundle(root.path(), "spsc_ring", Some(&drifted)).expect_err("drifted lock");
        assert!(err.contains("drift"), "{err}");
    }

    #[test]
    fn verify_bundle_rejects_a_missing_or_malformed_datum_hash() {
        let cases = [
            ("pub const MODULE: &str = \"x\";\n", "missing"),
            ("pub const DATUM_HASH: &str = \"c56c58b69c49224\";\n", "15 chars"),
            (
                "pub const DATUM_HASH: &str = \"c56c58b69c49224e0\";\n",
                "17 chars",
            ),
            (
                "pub const DATUM_HASH: &str = \"C56C58B69C49224E\";\n",
                "uppercase",
            ),
            (
                "pub const DATUM_HASH: &str = \"c56c58b69c49224g\";\n",
                "non-hex",
            ),
        ];
        for (text, label) in cases {
            let root = TempDir::new("malformed");
            let share = root.path().join("share").join("carat");
            std::fs::create_dir_all(root.path().join("lib")).expect("create lib dir");
            std::fs::create_dir_all(&share).expect("create share dir");
            std::fs::write(root.path().join("lib").join("libx.a"), b"!<arch>\n")
                .expect("write archive");
            std::fs::write(share.join("x.rs"), text).expect("write bindings");
            std::fs::write(share.join("datum.lock"), b"{}\n").expect("write lockfile");
            let err = verify_bundle(root.path(), "x", None).expect_err(label);
            assert!(err.contains("DATUM_HASH"), "{label}: {err}");
        }
    }

    #[test]
    fn verify_bundle_rejects_path_traversal_names() {
        let root = TempDir::new("names");
        for name in ["", "a/b", "a\\b", "../x", "..", "a/../b"] {
            let err = verify_bundle(root.path(), name, None).expect_err("bad name");
            assert!(err.contains("datum name"), "{name}: {err}");
        }
    }

    #[test]
    fn link_datum_copies_bindings_into_out_dir() {
        let root = TempDir::new("link");
        let lock = b"{\"examples/spsc_ring.h\":{}}\n";
        write_bundle(root.path(), "spsc_ring", SPSC_HASH, lock);
        let expected_lock = root.path().join("expected.lock");
        std::fs::write(&expected_lock, lock).expect("write expected lock");

        let out_dir = root.path().join("out");
        std::fs::create_dir_all(&out_dir).expect("create OUT_DIR");

        let var = format!("CARAT_FFI_TEST_BUNDLE_{}", std::process::id());
        std::env::set_var(&var, root.path());
        std::env::set_var("OUT_DIR", &out_dir);

        let info = link_datum(&var, "spsc_ring", Some(&expected_lock));
        assert_eq!(info.datum_hash, SPSC_HASH);

        let copied = out_dir.join("spsc_ring.rs");
        assert_eq!(
            std::fs::read_to_string(&copied).expect("read copied bindings"),
            std::fs::read_to_string(&info.rs_path).expect("read bundle bindings")
        );
    }
}
