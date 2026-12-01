# Carat 0.0.1

Datum Habitus as a dialect and set of conventions for C23, with an inspector
that measures every habit against its datum, a prover, and a gate.
**Read [docs/CARAT.md](docs/CARAT.md)**, the v0.0.1 specification (mirrored
from the Atrium vault, `foundry/Carat/`, which is the source of truth).
[CASE.md](CASE.md) is the original counter-brief to the Hedron sketch, filed
under the codename Calx.

Three parts, one tree:

- **Carat**, the dialect: `include/carat.h` and the conventions in [docs/REFERENCE.md](docs/REFERENCE.md).
- **C-POIRE 0.3**, healthy C23 as a condition catalog: [poire/C-POIRE.md](poire/C-POIRE.md).
- **C-TOPS 0.2**, the gate that judges every condition: [tops/C-TOPS.md](tops/C-TOPS.md),
  `c-tops.yaml`, `tops/laws.yaml`, `tops/profiles/`, run with `make gate`.

```sh
make && ./build/service          # native, tasks tier
make wasm && bun web/run.ts      # web and pure modi (wasm32, zero imports)
bun tools/carat.ts check          # costs, authority, tiers, labels, floors
bun tools/carat.ts bounds ratelimit_take
bun tools/carat.ts prove          # CBMC: laws, invariants, totality
bun tools/carat.ts spec batch.json  # law mutation: does a law notice a mutant?
bun test                         # negative fixtures, forgeries, C-POIRE and subset fixtures
make gate                        # C-TOPS: 13 layers, 39 laws (spec verdicts cached)
./experiments/gate-teeth.sh      # planted bugs vs the gate
./experiments/datum.sh           # the Datum Rule on make
./experiments/mutants.sh         # planted bugs vs the prover
bun experiments/latency.ts
bun cold/run.ts claude-haiku-5-5 # cold-start suite (needs the claude CLI)
```

Needs clang (Apple clang 21 works), Bun, CBMC (`brew install cbmc`), and
wasm-ld (`brew install lld`). The agent-facing reference is
[docs/REFERENCE.md](docs/REFERENCE.md).
