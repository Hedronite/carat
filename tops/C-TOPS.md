---
title: "C-TOPS"
subtitle: "Testing and Optimization Protocol Suite for C"
type: protocol
status: draft-for-review
version: 0.2.0
supersedes: "0.1.0 (repo, 2026-11-30)"
domain: foundry
created: "2026-11-30"
updated: "2026-12-01"
owner: "Evan Pincham"
author: "Claude Code (Opus 5.5, Halo copilot, castle)"
acceptance: human
frame: "[[foundry/datum-habitus/POIRE-TOPS]] 0.1.1"
structure: "adapted from Go-TOPS 0.4 (gate order, outcomes, verdicts, CRAP, mutation)"
conditions: "[[foundry/Carat/C-POIRE-v0.3.0]]"
dialect: "[[foundry/Carat/Carat-v0.0.1]]"
repository: "https://github.com/VirtualMachinist/carat (tops/C-TOPS.md mirrors this note)"
cross_refs:
  - "[[foundry/go-tops/GO_BUILD_SUITE]]"
tags: [tops, c-tops, c, carat, poire-tops, gate, mutation, cbmc]
---

> **Mirror.** Copied from the Atrium vault note `foundry/Carat/C-TOPS-v0.2.0.md`, which is the source of truth (2026-12-01). Edit the vault first, then copy here. `[[wikilinks]]` point at vault notes.

# C-TOPS 0.2.0

C-TOPS proves which C-POIRE conditions are present in a C23 code base, forecasts where the next ones will form, and refuses a merge that carries them. It is a written protocol, a law catalog, class profiles, an instance file and one runner: `bun tools/ctops.ts gate`.

## 1. Goals

1. Hold C to the five POIRE pillars with one gate order, the same for every author.
2. Catch what tests cannot: undefined behavior the optimizer exploits, memory errors, races, change risk, test suites that pass whatever the code does, and laws that pass whatever the code does.
3. Be honest. A layer that was not evaluated is reported as not evaluated, never as a pass. An empty result is a failure. An undecided check is counted as undecided.

## 2. Pins

| Tool | Pin | Role |
|---|---|---|
| clang | `Apple clang version 21.0.0` (from `c-tops.yaml`) | build, sanitizers, static analyzer, coverage, IR and AST for the inspector |
| clang-format | 23.1 | hygiene |
| llvm-profdata, llvm-cov | from the pinned toolchain | coverage, CRAP |
| CBMC | 6.11, `--c23` | evidence, spec |
| Bun | 1.4 | the runner and the Carat inspector |

## 3. Gate order

| # | Layer | Tier | Pass condition |
|---|---|---|---|
| 1 | **hygiene** | 0 | the toolchain matches its pin; every module named in `c-tops.yaml` exists; every source in canonical `clang-format` layout |
| 2 | **build** | 0 | every module and the entry point build at `-O2` with the pinned warnings under `-Werror` and every integer guard |
| 3 | **tests** | 1 | one run under ASan and UBSan with no recovery, with coverage on; at least one test ran; every test passed; every module has a test |
| 4 | **coverage** | 1 | the profile is non-empty; every module meets its class's line floor |
| 5 | **crap** | 1 | no function above its class cap (§5) |
| 6 | **mutation** | 1 | no unexplained survivor (§6) |
| 7 | **memory** | 1 | the clang static analyzer reports zero findings in every module |
| 8 | **parity** | 1 | every test gives the same exit code and stdout at `-O0` (ASan), `-O2` and `-O3` (traps) |
| 9 | **thread** | 1 | ThreadSanitizer is clean on every module whose class requires it |
| 10 | **evidence** | 1 | `carat prove --stale` leaves no refuted claim |
| 11 | **spec** | 1 | law mutation finds no unacknowledged spec gap, and no acknowledged "equivalent" mutant has a witness against it (§7) |
| 12 | **fuzz** | 2 | not mapped in 0.2.0 |
| ★ | **laws** | 0 | no law refuses; it runs last and reads the layers above |

`--max-tier N` runs tiers up to N; tier 1 is the merge gate. A layer runs only when the layers it needs passed; otherwise it is `not-reached`. The spec layer needs mutation and evidence.

## 4. Outcomes and verdicts

**Layer outcomes:** `pass`; `fail` (fails the gate); `skip` (no class requires it, it is above `--max-tier`, or `c-tops.yaml` disables it with a reason and an expiry); `not-run` (enabled with no command, fails); `not-reached` (a needed layer did not pass, fails); `vacuous` (an empty mutation or spec scope only); `tool-missing` (fails).

**Law verdicts:** `allow`; `ack` (a soft instance with an unexpired acknowledgement); `held` (under `ratchet`, within the baseline count for that law and module); `refuse` (fails the gate); `not-evaluated` (the reader is `judgment`, or its layer did not run).

Each law reads its own evidence: an analyzer law refuses only when a finding carries its checker name, a sanitizer law only when its sanitizer reported, a compiler law only when its warning fired, a CBMC law only from its own layer (C-28 from evidence, C-29 from spec). A failure is blamed on the law it breaks, not on every law that shares a layer.

## 5. CRAP

`CRAP(f) = comp(f)² × (1 − cov(f))³ + comp(f)`, with `cov(f)` the share of the function's code regions covered across every test binary.

`comp(f) = 1 + if + for + while + do + case + ?: + && + ||`. A `default:` adds nothing. **The cleanup discount:** an `if` with no `else` whose body is a single `goto` weighs zero. Single-exit cleanup is the cure C-POIRE prescribes for CC-07, and a metric must not charge for the cure.

Caps by class: `library-core` 8, `binary-service` 10, `runtime` 10. **Scar-guard:** do not split a function only to lower its score; review may reject such a split.

## 6. Mutation

The engine is native. Mutators follow Go-TOPS: `ARITHMETIC_BASE`, `CONDITIONALS_BOUNDARY`, `CONDITIONALS_NEGATION`, `INCREMENT_DECREMENT`, `INVERT_LOGICAL`, each replacing one token inside a function body.

- **Scope:** `mutation.scope` in `c-tops.yaml`. `changed` mutates lines changed against `HEAD` (every body line when there is no commit). `all` mutates every line in a function body. This repository uses `all`.
- **Not covered:** a mutant on a line the tests never ran survives without being built.
- **Only a test kills,** and every mutant runs under ASan and UBSan. In C a memory error is the failure that matters, so a mutant that writes out of bounds is killed by the sanitizer, not missed because the bytes happened to land somewhere valid.
- **The unmutated test** must pass before the first mutant and after the last.
- **Acknowledgement:** an explained survivor is recorded in `c-tops.yaml` with its file, line, mutator, reason and expiry. A reason that begins "equivalent" is a claim the spec layer tests (§7.4).

## 7. Spec: law mutation

Mutation tests the tests. The spec layer tests the laws.

### 7.1 Scope

Every viable mutant from the mutation layer, killed or not, in a module whose datum carries at least one claim (a law, an invariant, or a `CARAT_TOTAL` function). Mutants in modules with no claims are counted as `no-claims` and skipped.

### 7.2 Verdicts

For each mutant, `carat spec` (Carat §11) returns one of:

| Verdict | Meaning | Gate |
|---|---|---|
| `caught` | a law, invariant or totality claim fails on the mutant | pass |
| `equivalent` | every public function that reaches the mutated line behaves the same as the original, as the datum can observe it, for lengths up to 8 | pass |
| `gap` | a public function behaves differently while every claim holds: CBMC gives the counterexample | **fails** unless acknowledged |
| `unknown` | CBMC timed out, code without a body is reachable, or the state cannot be duplicated | pass, counted |
| `no-claims` | the module has nothing to check against | not counted |

### 7.3 Acknowledgement

A gap may be acknowledged under `spec.acks` in `c-tops.yaml`, with file, line, mutator, reason and expiry. C-29 is soft for this reason: some behaviour is deliberately left open by a datum, and saying so in writing is the cure.

### 7.4 Checking the mutation layer's acknowledgements

A mutation acknowledgement whose reason begins "equivalent" asserts that no test could kill the mutant. If the spec layer returns `gap` for that mutant, CBMC has found the witness that it is not equivalent, and the gate fails. The report also counts the acknowledgements CBMC confirmed.

### 7.5 Cache

Verdicts are stored in `evidence/spec.json`, keyed per module by a hash of the inspector, every datum, and the module's habit. A module whose key is unchanged reuses its verdicts. This is the second speed the Gemini review asked for: the first run over a code base is slow, and later runs pay only for what changed.

## 8. Laws

`tops/laws.yaml` holds one law per C-POIRE condition, 39 in all. A law names its reader: `carat` (a rule code of `carat check`), `compiler`, `analyzer`, `sanitizer`, `cbmc`, `tops` or `judgment`. Severity is `hard` (any instance refuses), `soft` (refuses unless acknowledged) or `advice` (counted, never blocks). The report lists every condition with no reader.

| Reader | Laws |
|---|---|
| carat | 24 |
| sanitizer | 3 |
| analyzer | 2 |
| compiler | 2 |
| cbmc | 2 (C-28 evidence, C-29 spec) |
| tops | 2 (C-25 build, C-31 CRAP) |
| judgment | 4 (C-32, C-41, C-42, C-51) |

## 9. Enforcement

`enforce: strict` fails on every refused instance. `enforce: ratchet` holds existing instances counted in `c-tops-baseline.json` (`bun tools/ctops.ts baseline` writes it), so a legacy code base adopts the gate and its counts only fall. 0.2.0 ratchets the `carat` laws only; coverage, CRAP and spec gate absolutely.

## 10. Report

`build/ctops/report.json`, schema `c-tops.report/1`: every layer with its outcome and detail, every law with its verdict, the conditions grouped by reader, and per-layer metrics (coverage per module, CRAP per function, every mutant with its status, the evidence ledger, every spec verdict).

## 11. Results on the Carat repository

Run on castle, 2026-12-01, `enforce: strict`, tier 1. Cold means the spec cache was empty.

| Layer | Outcome | Detail |
|---|---|---|
| hygiene | pass | Apple clang 21.0.0; 30 files in canonical format |
| build | pass | 10 files at `-O2`, `-Werror`, every integer guard |
| tests | pass | 9 test binaries under ASan and UBSan, no recovery |
| coverage | pass | every module at or above its floor; lowest 88.6% |
| crap | pass | 38 functions under their caps; worst `port_parse` at 8 (cap 8) |
| mutation | pass | 139 mutants (scope all): 116 killed, 16 survived and acknowledged, 7 not viable |
| memory | pass | 0 analyzer findings in 9 modules |
| parity | pass | same exit and stdout at `-O0`, `-O2`, `-O3` |
| thread | pass | TSan clean on `gate`, `carat_task`, `carat_cap` |
| evidence | pass | 33 claims: 28 proven, 5 checked, 0 assumed, 0 refuted |
| spec | pass | 85 mutants with claims: 53 caught, 3 equivalent, 0 gaps, 29 undecided; 3 acknowledgements confirmed |
| fuzz | skip | tier 2 |
| laws | pass | 39 laws: 35 allow, 4 not evaluated (C-32, C-41, C-42, C-51) |

Time: 755 s cold (the spec layer 711 s of it), 45 s warm. The spec layer's first run, before the missing laws were written, failed the gate with 15 gaps in five functions; [[foundry/Carat/Carat-v0.0.1]] §14 has the account.

## 12. Known limits of 0.2.0

- No fuzz layer. libFuzzer targets on every parser are tier 2 work.
- Mutation re-links every module for each mutant; a large code base needs per-module objects.
- The static analyzer sees one file at a time; leaks through cross-file ownership escape it.
- The spec layer's `equivalent` is bounded (lengths up to 8, arrays of up to 3 slices). Undecided verdicts pass the gate; a module where most verdicts are undecided has weak spec coverage, and the report shows it.
- A cold spec run is slow (minutes, with 8 workers); the cache makes later runs cheap.
- Run on macOS with Apple clang only.

## 13. What changed from 0.1.0

- **The spec layer** (§7), reading C-29, the law for C-POIRE's new CC-29.
- **`mutation.scope`**, so a repository with commits can still mutate every line.
- **Equivalent acknowledgements are checked** by CBMC instead of trusted.
- **Proofs time out.** A claim CBMC cannot settle in 300 s is retried with lengths up to 64 and otherwise graded `assumed`, never left running.
- **The subset rules** (`CARAT-ALLOW-001/002`) feed C-16, and the datum macro rule (`CARAT-HDR-004`) feeds C-20.

Filed 2026-12-01 with C-POIRE 0.3.0 and Carat 0.0.1.
