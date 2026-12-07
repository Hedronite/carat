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

          buildDatum =
            {
              name,
              src,
              header,
              impl,
              lockfile,
              extraIncludes ? [ ],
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
          inherit (s) carat carat-extract carat-runtime;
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
        in
        {
          bun-test = s.pkgs.stdenv.mkDerivation (({
            pname = "carat-bun-test";
            version = "0.2.0";
            src = self;
            nativeBuildInputs = [
              s.pkgs.bun
              s.carat
            ];
            dontConfigure = true;
            buildPhase = ''
              runHook preBuild
              ${s.sandboxWork}
              ${s.gateEnv}
              ${s.pkgs.bun}/bin/bun test tests/facts_oracle.test.ts
              ${s.pkgs.bun}/bin/bun test tests/neg.test.ts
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

          build-datum-ratelimit = s.buildDatum {
            name = "ratelimit";
            src = s.ratelimitAbiSrc;
            header = "examples/ratelimit.h";
            impl = "examples/ratelimit.c";
            lockfile = "${self}/datum.lock";
          };

          build-datum-spsc-ring = s.buildDatum {
            name = "spsc_ring";
            src = s.spscRingAbiSrc;
            header = "examples/spsc_ring.h";
            impl = "examples/spsc_ring.c";
            lockfile = "${self}/datum.lock";
          };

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