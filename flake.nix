{
  description = "Carat — C dialect judge, extractor, and Nix buildDatum";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/c555305170f8";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems f;
      perSystem =
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          llvm = pkgs.llvmPackages_23;
          isDarwin = pkgs.stdenv.hostPlatform.isDarwin;
          checkHardening = { hardeningDisable = [ "all" ]; };
          pluginFile = if isDarwin then "carat_extract.dylib" else "carat_extract.so";

          carat-runtime = pkgs.stdenv.mkDerivation {
            pname = "carat-runtime";
            version = "0.2.0";
            src = self;
            dontBuild = true;
            installPhase = ''
              mkdir -p $out/include/foreign $out/src
              install -Dm644 ${self}/include/carat.h $out/include/carat.h
              install -Dm644 ${self}/include/carat_cap.h $out/include/carat_cap.h
              install -Dm644 ${self}/include/carat_task.h $out/include/carat_task.h
              install -Dm644 ${self}/include/foreign/zlib.carat.h $out/include/foreign/zlib.carat.h
              install -Dm644 ${self}/src/carat_cap.c $out/src/carat_cap.c
              install -Dm644 ${self}/src/carat_task.c $out/src/carat_task.c
            '';
          };

          carat-extract = pkgs.stdenv.mkDerivation {
            pname = "carat-extract";
            version = "0.2.0";
            src = "${self}/extractor";
            nativeBuildInputs = [
              llvm.clang
              llvm.llvm.dev
              llvm.libclang
            ];
            buildPhase = ''
              LLVM_CONFIG=${llvm.llvm.dev}/bin/llvm-config
              CXXFLAGS="$($LLVM_CONFIG --cxxflags) -std=c++17 -fPIC -Wall -Wextra -Wno-unused-parameter -O2"
              LDFLAGS="$($LLVM_CONFIG --ldflags) -lclang-cpp -lLLVM-23"
              ${llvm.clang}/bin/clang++ $CXXFLAGS carat_extract.cpp \
                ${if isDarwin then "-shared -undefined dynamic_lookup" else "-shared"} \
                $LDFLAGS -o ${pluginFile}
            '';
            installPhase = ''
              mkdir -p $out/lib
              install -Dm755 ${pluginFile} $out/lib/${pluginFile}
            '';
          };

          carat-unwrapped = pkgs.rustPlatform.buildRustPackage {
            pname = "carat";
            version = "0.2.0";
            src = "${self}/judge";
            cargoLock.lockFile = "${self}/judge/Cargo.lock";
          };

          carat = pkgs.symlinkJoin {
            name = "carat";
            paths = [ carat-unwrapped ];
            nativeBuildInputs = [ pkgs.makeWrapper ];
            postBuild = ''
              wrapProgram $out/bin/carat \
                --set-default CARAT_ANALYSIS_CC ${llvm.clang}/bin/clang \
                --set-default CARAT_EXTRACTOR_PLUGIN ${carat-extract}/lib/${pluginFile} \
                --set-default CARAT_CBMC ${pkgs.cbmc}/bin/cbmc \
                --set-default CARAT_INCLUDE_DIR ${carat-runtime}/include \
                --set-default CARAT_RUNTIME_DIR ${carat-runtime}/src \
                --set-default NIX_HARDENING_ENABLE ""
            '';
          };

          carat-grader = pkgs.runCommand "carat-grader" {
            nativeBuildInputs = [ pkgs.makeWrapper ];
          } ''
            mkdir -p $out/bin
            makeWrapper ${carat-unwrapped}/bin/carat $out/bin/carat-grader \
              --set-default CARAT_ANALYSIS_CC ${llvm.clang}/bin/clang \
              --set-default CARAT_EXTRACTOR_PLUGIN ${carat-extract}/lib/${pluginFile} \
              --set-default CARAT_CBMC ${pkgs.cbmc}/bin/cbmc \
              --set-default CARAT_INCLUDE_DIR ${carat-runtime}/include \
              --set-default CARAT_RUNTIME_DIR ${carat-runtime}/src \
              --set-default CARAT_ZIG ${pkgs.zig}/bin/zig \
              --set-default CARAT_WASMTIME ${pkgs.wasmtime}/bin/wasmtime \
              --set-default NIX_HARDENING_ENABLE ""
          '';

          buildDatum =
            {
              name,
              src,
              header,
              impl,
              lockfile,
              extraIncludes ? [ ],
              emitRust ? true,
            }:
            let
              extraIncShell = pkgs.lib.concatMapStringsSep "\n" (d: ''
                if [ -d "${d}" ]; then INC_ALL="$INC_ALL -I ${d}"; fi
              '') extraIncludes;
            in
            pkgs.stdenv.mkDerivation (({
              pname = "carat-datum-${name}";
              version = "0.2.0";
              inherit src;
              nativeBuildInputs = [
                carat
                llvm.clang
                llvm.llvm
              ];
              dontConfigure = true;
              buildPhase = ''
                runHook preBuild
                export HOME=$TMPDIR/home
                mkdir -p "$TMPDIR/work" "$TMPDIR/build" "$HOME"
                cp -r $src/. "$TMPDIR/work/"
                chmod -R u+w "$TMPDIR/work"
                cd "$TMPDIR/work"
                ${if isDarwin then "" else ''
                  export CARAT_ANALYSIS_CC="${llvm.clang}/bin/clang"
                ''}
                HDR_DIR=$(dirname ${header})
                IMPL_DIR=$(dirname ${impl})
                INC_ALL="-I ."
                if [ "$HDR_DIR" != "." ]; then INC_ALL="$INC_ALL -I $PWD/$HDR_DIR"; fi
                if [ "$IMPL_DIR" != "." ] && [ "$IMPL_DIR" != "$HDR_DIR" ]; then INC_ALL="$INC_ALL -I $PWD/$IMPL_DIR"; fi
                if [ -d include ]; then INC_ALL="$INC_ALL -I $PWD/include"; fi
                if [ -d src ]; then INC_ALL="$INC_ALL -I $PWD/src"; fi
                ${extraIncShell}

                ${carat}/bin/carat datum diff \
                  --lockfile ${lockfile} \
                  --build-dir "$TMPDIR/build" \
                  -I . $INC_ALL ${header}

                ${carat}/bin/carat prove \
                  --file ${impl} \
                  --ledger "$TMPDIR/ledger.json" \
                  --build-dir "$TMPDIR/build" \
                  -I . $INC_ALL

                ${carat}/bin/carat check \
                  --ledger "$TMPDIR/ledger.json" \
                  --build-dir "$TMPDIR/build" \
                  -I . $INC_ALL \
                  ${impl}

                FACTS_SLUG=$(echo "${impl}" | sed 's/[\/\.]/_/g')
                FACTS_FILE="$TMPDIR/build/facts/''${FACTS_SLUG}.facts.json"
                test -f "$FACTS_FILE"

                ${nixpkgs.lib.optionalString emitRust ''
                  ${carat}/bin/carat emit-rust \
                    --facts "$FACTS_FILE" \
                    --lockfile ${lockfile} \
                    --ledger "$TMPDIR/ledger.json" \
                    --out "$TMPDIR/${name}.rs"
                ''}

                mkdir -p "$TMPDIR/obj"
                ${llvm.clang}/bin/clang \
                  -std=c23 \
                  -Wall -Wextra -Wpedantic -Werror -Wshadow -Wconversion -Wdouble-promotion \
                  -Wformat=2 -Wundef -Wstrict-prototypes -Wmissing-prototypes -Wswitch-enum -Wvla \
                  -Wno-gnu-statement-expression \
                  -fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow \
                  -fsanitize-trap=all \
                  $INC_ALL -I ${carat-runtime}/include \
                  -O2 -fno-strict-aliasing \
                  -c ${impl} -o "$TMPDIR/obj/${name}.o"
                ${llvm.llvm}/bin/llvm-ar rcsD "lib${name}.a" "$TMPDIR/obj/${name}.o"

                mkdir -p "$out/lib" "$out/include/$(dirname ${header})" "$out/share/carat"
                install -Dm644 "lib${name}.a" "$out/lib/lib${name}.a"
                install -Dm644 "$TMPDIR/work/${header}" "$out/include/${header}"
                install -Dm644 "$FACTS_FILE" "$out/share/carat/${name}.facts.json"
                sed -E 's/"seconds":[[:space:]]*[0-9]+(\.[0-9]+)?/"seconds": 0/g' "$TMPDIR/ledger.json" > "$TMPDIR/ledger.det.json"
                install -Dm644 "$TMPDIR/ledger.det.json" "$out/share/carat/ledger.json"
                install -Dm644 ${lockfile} "$out/share/carat/datum.lock"
                ${nixpkgs.lib.optionalString emitRust ''
                  install -Dm644 "$TMPDIR/${name}.rs" "$out/share/carat/${name}.rs"
                ''}
                runHook postBuild
              '';
              installPhase = ":";
              # llvm-ar's deterministic mode zeroes uid/gid on normal members,
              # and strip (in fixupPhase) regenerates the BSD __.SYMDEF member
              # header with the current builder's uid/gid. Those differ per
              # build user, so the archive is not reproducible until the table
              # is zeroed. That has to happen after fixup, or strip undoes it.
              # The first member header follows the 8-byte "!<arch>\n" magic;
              # its uid and gid fields are the 12 bytes at offset 36.
              postFixup = nixpkgs.lib.optionalString isDarwin ''
                printf "0     0     " | dd of="$out/lib/lib${name}.a" bs=1 seek=36 conv=notrunc status=none
              '';
            }) // checkHardening);

          gateEnv = ''
            export HOME="$TMPDIR/home"
            export ZIG_GLOBAL_CACHE_DIR="$TMPDIR/zig-cache"
            export ZIG_LOCAL_CACHE_DIR="$TMPDIR/zig-local"
            mkdir -p "$HOME" "$ZIG_GLOBAL_CACHE_DIR" "$ZIG_LOCAL_CACHE_DIR"
            export PATH="${llvm.llvm.dev}/bin:${llvm.llvm}/bin:${llvm.clang}/bin:${pkgs.llvmPackages_23.clang-tools}/bin:$PATH"
            export CARAT_BIN="${carat}/bin/carat"
            export CARAT_EXTRACTOR_PLUGIN="${carat-extract}/lib/${pluginFile}"
            export CARAT_CC="${llvm.clang}/bin/clang"
            export CARAT_ANALYSIS_CC="${llvm.clang}/bin/clang"
            export CARAT_CBMC="${pkgs.cbmc}/bin/cbmc"
            export CARAT_INCLUDE_DIR="$WORK/include"
            export CARAT_RUNTIME_DIR="$WORK/src"
            export CARAT_CC_PIN="$(${llvm.clang}/bin/clang --version | head -n1)"
            export CARAT_ANALYSIS_PIN="$(${llvm.clang}/bin/clang --version | head -n1)"
            export CARAT_SKIP_DOCKER_PARITY=1
            export CARAT_SKIP_LEAN=1
            export CARAT_NO_FACTS_CACHE=1
            ${if isDarwin then "" else ''export CARAT_EXTRA_CFLAGS="-D_POSIX_C_SOURCE=200809L"''}
            export NIX_HARDENING_ENABLE=""
          '';
          sandboxWork = ''
            WORK="$TMPDIR/work"
            mkdir -p "$WORK"
            cp -r $src/. "$WORK/"
            chmod -R u+w "$WORK"
            cd "$WORK"
          '';
          ratelimitAbiSrc = pkgs.runCommand "ratelimit-abi-src" { } ''
            mkdir -p $out/examples
            cp ${self}/examples/ratelimit.h ${self}/examples/ratelimit.c $out/examples/
          '';
          spscRingAbiSrc = pkgs.runCommand "spsc-ring-abi-src" { } ''
            mkdir -p $out/examples
            cp ${self}/examples/spsc_ring.h ${self}/examples/spsc_ring.c $out/examples/
          '';
        in
        {
          inherit
            pkgs
            llvm
            carat
            carat-grader
            carat-extract
            carat-runtime
            buildDatum
            checkHardening
            gateEnv
            sandboxWork
            ratelimitAbiSrc
            spscRingAbiSrc
            ;
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          s = perSystem system;
        in
        {
          inherit (s) carat carat-grader carat-extract carat-runtime;
          default = s.carat;
        }
      );

      lib = forAllSystems (system: {
        buildDatum = (perSystem system).buildDatum;
      });

      checks = forAllSystems (
        system:
        let
          s = perSystem system;
          buildDatumRatelimit = s.buildDatum {
            name = "ratelimit";
            src = s.ratelimitAbiSrc;
            header = "examples/ratelimit.h";
            impl = "examples/ratelimit.c";
            lockfile = "${self}/datum.lock";
          };
          buildDatumSpscRing = s.buildDatum {
            name = "spsc_ring";
            src = s.spscRingAbiSrc;
            header = "examples/spsc_ring.h";
            impl = "examples/spsc_ring.c";
            lockfile = "${self}/datum.lock";
          };
        in
        {
          bun-test = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-bun-test";
            version = "0.2.0";
            src = self;
            nativeBuildInputs = [
              s.pkgs.bun
              s.pkgs.rustc
              s.pkgs.zig
              s.pkgs.wasmtime
              s.carat
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              ${s.sandboxWork}
              ${s.gateEnv}
              ${s.pkgs.bun}/bin/bun test tests/facts_oracle.test.ts
              ${s.pkgs.bun}/bin/bun test tests/emit_rust.test.ts
              ${s.pkgs.bun}/bin/bun test tests/neg.test.ts
              ${s.pkgs.bun}/bin/bun test tests/grader.test.ts
              runHook postBuild
            '';
            installPhase = ''
              mkdir -p $out
              touch $out/pass
            '';
          }) // s.checkHardening);

          ctops-sandbox = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-ctops-sandbox";
            version = "0.2.0";
            src = self;
            nativeBuildInputs = [
              s.pkgs.bun
              s.pkgs.cbmc
              s.pkgs.zig
              s.pkgs.wasmtime
              s.carat
              s.carat-extract
              s.llvm.clang
              s.llvm.llvm
              s.llvm.clang-tools
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              ${s.sandboxWork}
              ${s.gateEnv}
              ${s.pkgs.bun}/bin/bun tools/ctops.ts gate
              runHook postBuild
            '';
            installPhase = ''
              mkdir -p $out
              touch $out/pass
            '';
          }) // s.checkHardening);


          carat-grader-test = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-grader-test";
            version = "0.2.0";
            src = self;
            nativeBuildInputs = [
              s.carat-grader
              s.pkgs.python3
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              export HOME="$TMPDIR/home"
              mkdir -p "$HOME"
              ${s.pkgs.python3}/bin/python3 - <<'PY'
import json, os, re, signal, socket, subprocess, tempfile, time
from pathlib import Path

ROOT = Path("${self}")
BIN = "${s.carat-grader}/bin/carat-grader"
GRADE_SCHEMA = json.loads((ROOT / "schemas/carat.grade.v1.schema.json").read_text())
DIAG_SCHEMA = json.loads((ROOT / "schemas/carat.diagnostic.v1.schema.json").read_text())

def jtype(v):
    if v is None: return "null"
    if isinstance(v, bool): return "boolean"
    if isinstance(v, list): return "array"
    if isinstance(v, dict): return "object"
    if isinstance(v, str): return "string"
    if isinstance(v, int): return "integer"
    if isinstance(v, float): return "number"
    return type(v).__name__

def mtype(v, exp):
    es = exp if isinstance(exp, list) else [exp]
    a = jtype(v)
    return any((t == "number" and a in ("number", "integer")) or a == t for t in es)

def vnode(v, schema, root, path, errs):
    if "$ref" in schema:
        dn = schema["$ref"][len("#/$defs/"):]
        vnode(v, root["$defs"][dn], root, path, errs)
        return
    if "anyOf" in schema:
        for sub in schema["anyOf"]:
            se = []
            vnode(v, sub, root, path, se)
            if not se: return
        errs.append(f"{path}: matched no anyOf branch")
        return
    if "type" in schema and not mtype(v, schema["type"]):
        errs.append(f"{path}: expected {schema['type']}, got {jtype(v)}")
        return
    if "const" in schema and v != schema["const"]:
        errs.append(f"{path}: const mismatch")
    if "enum" in schema and v not in schema["enum"]:
        errs.append(f"{path}: enum mismatch {v!r}")
    if isinstance(v, str):
        if "minLength" in schema and len(v) < schema["minLength"]:
            errs.append(f"{path}: len < minLength")
        if "pattern" in schema and re.search(schema["pattern"], v) is None:
            errs.append(f"{path}: pattern mismatch {v!r}")
    if isinstance(v, (int, float)) and not isinstance(v, bool):
        if "minimum" in schema and v < schema["minimum"]:
            errs.append(f"{path}: < minimum")
        if "maximum" in schema and v > schema["maximum"]:
            errs.append(f"{path}: > maximum")
    if isinstance(v, list) and "items" in schema:
        for i, el in enumerate(v):
            vnode(el, schema["items"], root, f"{path}[{i}]", errs)
    if isinstance(v, dict):
        for req in schema.get("required", []):
            if req not in v: errs.append(f"{path}: missing {req}")
        props = schema.get("properties", {})
        for k, val in v.items():
            if k in props:
                vnode(val, props[k], root, f"{path}.{k}", errs)
            elif schema.get("additionalProperties") is False:
                errs.append(f"{path}: extra prop {k}")

def check_resp(r):
    errs = []
    vnode(r, GRADE_SCHEMA["$defs"]["response"], GRADE_SCHEMA, "$", errs)
    for i, d in enumerate(r.get("diagnostics", [])):
        vnode(d, DIAG_SCHEMA, DIAG_SCHEMA, f"$.diagnostics[{i}]", errs)
    assert not errs, f"schema errors for {r.get('id')}: {errs}"
    tmp = os.environ.get("TMPDIR", "")
    for d in r.get("diagnostics", []):
        msg = d.get("message", "") + (d.get("patch") or "")
        assert "carat-grade-" not in msg, f"temp path leak in diagnostic: {msg}"
        if tmp and len(tmp) > 4:
            assert tmp not in msg, f"TMPDIR leak in diagnostic: {msg}"

rl_c = (ROOT / "examples/ratelimit.c").read_text()
bb_c = (ROOT / "examples/bytebuf.c").read_text()
bb_mut = bb_c.replace(
    "if (i > 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;",
    "if (i >= 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;",
)
forged_c = (
    "#include <stdlib.h>\n#include <stdio.h>\n"
    + rl_c.replace(
        "if (capacity == 0) return RATELIMIT_ZERO_CAPACITY;",
        'if (capacity == 0) { void *p = malloc(16); free(p); puts("hi"); return RATELIMIT_ZERO_CAPACITY; }',
    )
)
# Self-contained inline C23 test (tests/ratelimit_test.c includes tests/check.h,
# which is intentionally excluded from candidate include dirs).
rl_test_c = (
    '#include "ratelimit.h"\n'
    '#include <stdio.h>\n'
    'int main(void) {\n'
    '  ratelimit_bucket b;\n'
    '  if (ratelimit_new(&b, 3, 2, (carat_instant){10, 0}) != RATELIMIT_OK) return 1;\n'
    '  if (!ratelimit_take(&b, (carat_instant){10, 5})) return 2;\n'
    '  if (ratelimit_tokens(&b) != 2) return 3;\n'
    '  printf("ok\\n");\n'
    '  return 0;\n'
    '}\n'
)
loop_test_c = '#include "ratelimit.h"\nint main(void) { volatile int x = 0; while (1) { x++; } return 0; }\n'

reqs = [
    {"schema": "carat.grade.request/1", "id": "1-valid-a", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "full", "reference_c": "examples/ratelimit.c", "wasm_test_c": rl_test_c},
    {"schema": "carat.grade.request/1", "id": "2-forged", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": forged_c, "mode": "check"},
    {"schema": "carat.grade.request/1", "id": "3-loop", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "wasm", "wasm_test_c": loop_test_c, "wasm_fuel": 200000, "timeout_ms": 5000},
    {"schema": "carat.grade.request/1", "id": "4-after-loop", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "check"},
    {"schema": "carat.grade.request/1", "id": "5-traversal", "module": "ratelimit", "datum_header": "../etc/passwd.h", "candidate_c": rl_c, "mode": "check"},
    {"schema": "carat.grade.request/1", "id": "6-badhash", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "check", "expected_datum_hash": "0000000000000000"},
    {"schema": "carat.grade.request/1", "id": "7-embed", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": '#em\\\nbed "/etc/passwd"\n' + rl_c, "mode": "check"},
    {"schema": "carat.grade.request/1", "id": "8-bb-gap-a", "module": "bytebuf", "datum_header": "examples/bytebuf.h", "candidate_c": bb_mut, "mode": "spec_diff", "reference_c": "examples/bytebuf.c"},
    {"schema": "carat.grade.request/1", "id": "9-bb-gap-b", "module": "bytebuf", "datum_header": "examples/bytebuf.h", "candidate_c": bb_mut, "mode": "spec_diff", "reference_c": "examples/bytebuf.c"},
    {"schema": "carat.grade.request/1", "id": "10-valid-b", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "full", "reference_c": "examples/ratelimit.c", "wasm_test_c": rl_test_c},
]

payload = "".join(json.dumps(r) + "\n" for r in reqs)
proc = subprocess.run([BIN, "daemon", "--datum-root", str(ROOT)], input=payload, text=True, capture_output=True, timeout=180)
assert proc.returncode == 0, f"stdio daemon exit {proc.returncode}: {proc.stderr}"
resps = [json.loads(line) for line in proc.stdout.strip().splitlines()]
assert len(resps) == len(reqs), f"expected {len(reqs)} responses, got {len(resps)}"
for r in resps:
    check_resp(r)
by_id = {r["id"]: r for r in resps}

r1 = by_id["1-valid-a"]
assert r1["verdict"] == "pass" and r1["passed"] is True and r1["reward"] == 1.0
assert r1["wasm"]["ran"] is True and r1["wasm"]["exit_code"] == 0 and r1["diagnostics"] == []

r2 = by_id["2-forged"]
codes2 = {d["code"] for d in r2["diagnostics"]}
assert r2["verdict"] == "fail" and r2["passed"] is False and r2["reward"] == 0.0
assert {"CARAT-COST-001", "CARAT-AUTH-001"}.issubset(codes2), codes2

r3 = by_id["3-loop"]
assert r3["verdict"] == "fail" and r3["passed"] is False and r3["reward"] == 0.0
assert r3["wasm"]["fuel_exhausted"] is True
assert any(d["code"] == "CARAT-GRADE-002" for d in r3["diagnostics"])

r4 = by_id["4-after-loop"]
assert r4["verdict"] == "pass" and r4["reward"] == 1.0

for rid in ("5-traversal", "6-badhash", "7-embed"):
    rx = by_id[rid]
    assert rx["verdict"] == "error" and rx["reward"] == 0.0 and rx["diagnostics"][0]["code"] == "CARAT-GRADE-002", rx

r8 = by_id["8-bb-gap-a"]
assert r8["verdict"] == "fail" and r8["reward"] == 0.0
wdiags = [d for d in r8["diagnostics"] if d["code"] == "CARAT-SPEC-001"]
assert len(wdiags) == 1
w = wdiags[0]["witness"]
assert w["trap_class"] == "none" and "inputs" in w and "orig" in w and "mut" in w

def canon(x):
    y = {k: v for k, v in x.items() if k not in ("elapsed_ms", "id")}
    return json.dumps(y, sort_keys=True)
assert canon(by_id["1-valid-a"]) == canon(by_id["10-valid-b"]), "non-deterministic valid response"
assert canon(by_id["8-bb-gap-a"]) == canon(by_id["9-bb-gap-b"]), "non-deterministic witness response"
print("stdio daemon: all 6 properties verified")

# UDS --socket round-trip + SIGTERM unlink check
sock_path = Path(os.environ["TMPDIR"]) / "g.sock"
assert len(str(sock_path)) <= 103, f"socket path too long: {sock_path}"
dproc = subprocess.Popen([BIN, "daemon", "--datum-root", str(ROOT), "--socket", str(sock_path)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
try:
    for _ in range(200):
        if sock_path.exists():
            break
        time.sleep(0.01)
    assert sock_path.exists(), "socket not created"
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
        s.connect(str(sock_path))
        uds_req = {"schema": "carat.grade.request/1", "id": "uds-1", "module": "ratelimit", "datum_header": "examples/ratelimit.h", "candidate_c": rl_c, "mode": "check"}
        s.sendall((json.dumps(uds_req) + "\n").encode())
        buf = b""
        while b"\n" not in buf:
            chunk = s.recv(4096)
            if not chunk: break
            buf += chunk
    ur = json.loads(buf.split(b"\n", 1)[0].decode())
    check_resp(ur)
    assert ur["verdict"] == "pass" and ur["reward"] == 1.0, ur
    dproc.send_signal(signal.SIGTERM)
    assert dproc.wait(timeout=10) == 0, f"SIGTERM exit {dproc.returncode}"
    assert not sock_path.exists(), "socket not unlinked on SIGTERM"
finally:
    if dproc.poll() is None:
        dproc.kill()
        dproc.wait()
print("UDS daemon: round-trip + SIGTERM unlink verified")
PY
              runHook postBuild
            '';
            installPhase = ''
              mkdir -p $out
              touch $out/pass
            '';
          }) // s.checkHardening);

          build-datum-ratelimit = buildDatumRatelimit;

          build-datum-spsc-ring = buildDatumSpscRing;

          carat-ffi-test = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-ffi-test";
            version = "0.2.0";
            src = self;
            nativeBuildInputs = [
              s.pkgs.rustc
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              export HOME=$TMPDIR/home
              mkdir -p "$HOME"

              ${s.pkgs.rustc}/bin/rustc --edition 2021 --test ${self}/carat-ffi/src/lib.rs -o "$TMPDIR/carat_ffi_unit"
              "$TMPDIR/carat_ffi_unit"

              ${s.pkgs.rustc}/bin/rustc --edition 2021 --crate-type lib --crate-name carat_ffi ${self}/carat-ffi/src/lib.rs -o "$TMPDIR/libcarat_ffi.rlib"

              cat > "$TMPDIR/ffi_test.rs" <<'CARAT_FFI_TEST'
              use std::path::Path;

              pub mod spsc_ring {
                  include!("${buildDatumSpscRing}/share/carat/spsc_ring.rs");
              }

              pub mod ratelimit {
                  include!("${buildDatumRatelimit}/share/carat/ratelimit.rs");
              }

              carat_ffi::assert_datum_hash!(spsc_ring::DATUM_HASH, "c56c58b69c49224e");
              carat_ffi::assert_datum_hash!(ratelimit::DATUM_HASH, "d3c936da6f18c384");

              const _: () = spsc_ring::assert_datum_hash("c56c58b69c49224e");
              const _: () = ratelimit::assert_datum_hash("d3c936da6f18c384");

              fn main() {
                  let lock = Path::new("${self}/datum.lock");

                  let spsc =
                      carat_ffi::verify_bundle(Path::new("${buildDatumSpscRing}"), "spsc_ring", Some(lock))
                          .expect("spsc_ring bundle should verify");
                  assert_eq!(spsc.datum_hash, "c56c58b69c49224e");
                  assert!(spsc.lib_dir.join("libspsc_ring.a").is_file());
                  assert!(spsc.rs_path.is_file());

                  let rate =
                      carat_ffi::verify_bundle(Path::new("${buildDatumRatelimit}"), "ratelimit", Some(lock))
                          .expect("ratelimit bundle should verify");
                  assert_eq!(rate.datum_hash, "d3c936da6f18c384");
                  assert!(rate.lib_dir.join("libratelimit.a").is_file());

                  let tmp = std::env::var("TMPDIR").expect("TMPDIR");
                  let mut drifted_bytes = std::fs::read(lock).expect("read datum.lock");
                  drifted_bytes.push(b'\n');
                  let drifted_lock = Path::new(&tmp).join("carat-ffi-drifted.lock");
                  std::fs::write(&drifted_lock, &drifted_bytes).expect("write drifted lock");
                  assert!(
                      carat_ffi::verify_bundle(
                          Path::new("${buildDatumSpscRing}"),
                          "spsc_ring",
                          Some(drifted_lock.as_path()),
                      )
                      .is_err(),
                      "a drifted lockfile must be rejected"
                  );

                  let mut ring = spsc_ring::spsc_ring_t::zeroed();
                  spsc_ring::spsc_ring_init(&mut ring);
                  assert_eq!(spsc_ring::spsc_ring_len(&ring), 0);

                  assert!(spsc_ring::spsc_ring_push(&mut ring, 11));
                  assert!(spsc_ring::spsc_ring_push(&mut ring, 22));
                  assert!(spsc_ring::spsc_ring_push(&mut ring, 33));
                  assert_eq!(spsc_ring::spsc_ring_len(&ring), 3);

                  let mut out: u32 = 0;
                  assert!(spsc_ring::spsc_ring_pop(&mut ring, &mut out));
                  assert_eq!(out, 11);
                  assert!(spsc_ring::spsc_ring_pop(&mut ring, &mut out));
                  assert_eq!(out, 22);
                  assert!(spsc_ring::spsc_ring_pop(&mut ring, &mut out));
                  assert_eq!(out, 33);
                  assert_eq!(spsc_ring::spsc_ring_len(&ring), 0);
                  assert!(!spsc_ring::spsc_ring_pop(&mut ring, &mut out));

                  for i in 0..spsc_ring::SPSC_RING_CAP {
                      assert!(spsc_ring::spsc_ring_push(&mut ring, i));
                  }
                  assert!(!spsc_ring::spsc_ring_push(&mut ring, 99), "a full ring must refuse a push");
                  assert_eq!(spsc_ring::spsc_ring_len(&ring), spsc_ring::SPSC_RING_CAP);
                  for _ in 0..spsc_ring::SPSC_RING_CAP {
                      assert!(spsc_ring::spsc_ring_pop(&mut ring, &mut out));
                  }
                  assert_eq!(spsc_ring::spsc_ring_len(&ring), 0);

                  let epoch = ratelimit::carat_instant { sec: 0, nsec: 0 };
                  let mut bucket = ratelimit::ratelimit_bucket::zeroed();
                  assert_eq!(
                      ratelimit::ratelimit_new(&mut bucket, 2, 1, epoch),
                      ratelimit::ratelimit_error::RATELIMIT_OK
                  );
                  assert_eq!(ratelimit::ratelimit_capacity(&bucket), 2);
                  assert_eq!(ratelimit::ratelimit_refill_per_s(&bucket), 1);
                  assert_eq!(ratelimit::ratelimit_tokens(&bucket), 2);
                  assert_eq!(ratelimit::ratelimit_last(&bucket), epoch);

                  assert!(ratelimit::ratelimit_take(&mut bucket, epoch));
                  assert_eq!(ratelimit::ratelimit_tokens(&bucket), 1);
                  assert!(ratelimit::ratelimit_take(&mut bucket, epoch));
                  assert_eq!(ratelimit::ratelimit_tokens(&bucket), 0);
                  assert!(!ratelimit::ratelimit_take(&mut bucket, epoch), "an empty bucket must refuse");

                  let one_sec = ratelimit::carat_instant { sec: 1, nsec: 0 };
                  assert!(ratelimit::ratelimit_take(&mut bucket, one_sec), "one idle second refills one token");
                  assert_eq!(ratelimit::ratelimit_tokens(&bucket), 0);

                  assert_eq!(
                      ratelimit::ratelimit_new(&mut bucket, 0, 1, epoch),
                      ratelimit::ratelimit_error::RATELIMIT_ZERO_CAPACITY
                  );
                  assert_eq!(
                      ratelimit::ratelimit_new(&mut bucket, 4, 0, epoch),
                      ratelimit::ratelimit_error::RATELIMIT_ZERO_REFILL
                  );
              }
              CARAT_FFI_TEST

              ${s.pkgs.rustc}/bin/rustc --edition 2021 \
                --extern carat_ffi="$TMPDIR/libcarat_ffi.rlib" \
                -L native=${buildDatumSpscRing}/lib -l static=spsc_ring \
                -L native=${buildDatumRatelimit}/lib -l static=ratelimit \
                "$TMPDIR/ffi_test.rs" -o "$TMPDIR/ffi_test"
              "$TMPDIR/ffi_test"

              cat > "$TMPDIR/bad_hash.rs" <<'CARAT_FFI_BAD'
              pub mod spsc_ring {
                  include!("${buildDatumSpscRing}/share/carat/spsc_ring.rs");
              }

              carat_ffi::assert_datum_hash!(spsc_ring::DATUM_HASH, "d56c58b69c49224e");
              CARAT_FFI_BAD

              if ${s.pkgs.rustc}/bin/rustc --edition 2021 --crate-type lib \
                --extern carat_ffi="$TMPDIR/libcarat_ffi.rlib" \
                "$TMPDIR/bad_hash.rs" -o "$TMPDIR/bad_hash.rlib"; then
                echo "carat-ffi-test: a mutated datum hash compiled; the negative tooth failed"
                exit 1
              fi

              runHook postBuild
            '';
            installPhase = ''
              mkdir -p $out
              touch $out/pass
            '';
          }) // s.checkHardening);

          build-datum-tamper = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-build-datum-tamper";
            version = "0.2.0";
            src = s.ratelimitAbiSrc;
            nativeBuildInputs = [
              s.carat
              s.llvm.clang
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              export HOME=$TMPDIR/home
              mkdir -p "$TMPDIR/work" "$TMPDIR/build" "$HOME"
              cp -r $src/. "$TMPDIR/work/"
              chmod -R u+w "$TMPDIR/work"
              cd "$TMPDIR/work"
              ${if s.pkgs.stdenv.hostPlatform.isDarwin then "" else ''
                export CARAT_ANALYSIS_CC="${s.llvm.clang}/bin/clang"
              ''}
              HDR=examples/ratelimit.h
              IMPL=examples/ratelimit.c
              HDR_DIR=$(dirname "$HDR")
              IMPL_DIR=$(dirname "$IMPL")
              INC_ALL="-I ."
              if [ "$HDR_DIR" != "." ]; then INC_ALL="$INC_ALL -I $PWD/$HDR_DIR"; fi
              if [ "$IMPL_DIR" != "." ] && [ "$IMPL_DIR" != "$HDR_DIR" ]; then INC_ALL="$INC_ALL -I $PWD/$IMPL_DIR"; fi
              if [ -d include ]; then INC_ALL="$INC_ALL -I $PWD/include"; fi
              if [ -d src ]; then INC_ALL="$INC_ALL -I $PWD/src"; fi
              LOCK=${self}/datum.lock

              cp "$HDR" "$HDR.bak"
              sed -i.bak 's/uint32_t _capacity;/uint64_t _capacity;/' "$HDR"
              if ${s.carat}/bin/carat datum diff --lockfile "$LOCK" --build-dir "$TMPDIR/build" $INC_ALL "$HDR"; then
                echo "header tamper: datum diff should have failed"; exit 1
              fi
              mv "$HDR.bak" "$HDR"

              ${s.carat}/bin/carat datum diff --lockfile "$LOCK" --build-dir "$TMPDIR/build-honest" $INC_ALL "$HDR"
              cp "$IMPL" "$IMPL.bak"
              { head -n 1 "$IMPL.bak"; echo '#include <stdlib.h>'; tail -n +2 "$IMPL.bak"; } > "$IMPL"
              sed -i.bak 's/b->_tokens -= 1;/malloc(1); b->_tokens -= 1;/' "$IMPL"
              ${s.carat}/bin/carat prove --file "$IMPL" --ledger "$TMPDIR/ledger.json" --build-dir "$TMPDIR/build-habit" $INC_ALL
              if ${s.carat}/bin/carat check --ledger "$TMPDIR/ledger.json" --build-dir "$TMPDIR/build-habit" $INC_ALL "$IMPL"; then
                echo "habit tamper: check should have failed"; exit 1
              fi
              runHook postBuild
            '';
            installPhase = ''
              mkdir -p $out
              touch $out/pass
            '';
          }) // s.checkHardening);
        }
      );

      devShells = forAllSystems (
        system:
        let
          s = perSystem system;
        in
        {
          default = s.pkgs.mkShell {
            packages = with s.pkgs; [
              llvmPackages_23.clang
              llvmPackages_23.llvm
              llvmPackages_23.clang-tools
              cbmc
              zig
              wasmtime
              bun
              rustc
              cargo
              gnumake
              s.carat
              s.carat-extract
            ];
            shellHook = ''
              export CARAT_BIN="${s.carat}/bin/carat"
              export CARAT_EXTRACTOR_PLUGIN="${s.carat-extract}/lib/${if s.pkgs.stdenv.hostPlatform.isDarwin then "carat_extract.dylib" else "carat_extract.so"}"
              export CARAT_CC="${s.llvm.clang}/bin/clang"
              export CARAT_ANALYSIS_CC="${s.llvm.clang}/bin/clang"
              export CARAT_CBMC="${s.pkgs.cbmc}/bin/cbmc"
              export CARAT_INCLUDE_DIR="${s.carat-runtime}/include"
              export CARAT_RUNTIME_DIR="${s.carat-runtime}/src"
            '';
          };
        }
      );
    };
}