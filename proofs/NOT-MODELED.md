# What `proofs/` Does Not Model

Following Carat §17.5, each Lean 4 proof is explicit about its trust boundary:

1. **Clang & Extractor Faithfulness:** `DatumComposition.lean` and `MeasureUpperBounds.lean` assume `Program.direct`, `Program.calls`, and `CallbackProgram.fnRefs` accurately reflect the C23 source and LLVM IR emitted by `extractor/carat_extract.cpp`. That boundary is tested by `tests/neg.test.ts` and `tests/facts_oracle.test.ts`, not proved in Lean.
2. **Acyclic / Bounded Call Depth:** `wholeMeasure` and `ExecTrace` are indexed by call depth `n` (corresponding to `CARAT-STACK-001` rejecting call cycles). Unbounded recursion without `CARAT-STACK-001` is outside this model.
3. **Header-vs-Impl Consistency (`CARAT-LINK-002`, `datum.lock`):** Cross-TU ABI/signature equality is enforced by `carat.facts/1` prototype checks and `datum check`, assumed as `Program.datum` here.
4. **Subset & CBMC Completeness:** `SubsetNonForgery.lean` models the Carat AST/cast allowlist (`ALLOW_KINDS`, `CAST_IMPLICIT`, `CAST_EXPLICIT`, `CARAT-PRIV-*`) rather than full C23 operational semantics; `LawMutationHonesty.lean` relies on CBMC's bit-vector/SAT completeness within `InputBound` (`lengths <= 8`).
