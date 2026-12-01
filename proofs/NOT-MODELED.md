# What `proofs/` Does Not Model

Following Carat §17.5, each Lean 4 proof is explicit about its trust boundary:

1. **Clang & Extractor Faithfulness:** `DatumComposition.lean` assumes `Program.direct` and `Program.calls` (including indirect callback `fn_refs`) accurately reflect the C23 source and LLVM IR. That boundary is tested by `tests/neg.test.ts` and `tests/facts_oracle.test.ts`, not proved in Lean.
2. **Acyclic / Bounded Call Depth:** `wholeMeasure` is indexed by call depth `n` (corresponding to `CARAT-STACK-001` rejecting call cycles). Unbounded recursion without `CARAT-STACK-001` is outside this model.
3. **Header-vs-Impl Consistency (`CARAT-LINK-002`, `datum.lock`):** Cross-TU ABI/signature equality is enforced by `carat.facts/1` prototype checks and `datum check`, assumed as `Program.datum` here.
