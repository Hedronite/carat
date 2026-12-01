/-!
# Theorem 4: Law Mutation Is Honest

Formalizes Carat §11 and §17.5 Theorem 4:
1. A `gap` verdict from law mutation implies a concrete behavioral difference
   between the original program and the mutant on a bounded input while every
   declared law still holds.
2. An `equivalent` verdict implies no input within the stated bound (`InputBound`)
   can distinguish the original program from the mutant.
-/

namespace Carat

/-- Bounded input domain for CBMC law-mutation verification (e.g., lengths <= 8). -/
structure LawSpec (Input Output : Type) where
  lawsHold : (Input → Output) → Prop
  inBound : Input → Prop

inductive SpecVerdict where
  | caught
  | gap
  | equivalent
  deriving DecidableEq, Repr

/-- Soundness predicate linking a `SpecVerdict` to semantic behavior of `orig` and `mutant`. -/
def VerdictSound {Input Output : Type} (S : LawSpec Input Output)
    (orig mutant : Input → Output) : SpecVerdict → Prop
  | .caught => ¬ S.lawsHold mutant
  | .gap => S.lawsHold mutant ∧ ∃ x, S.inBound x ∧ orig x ≠ mutant x
  | .equivalent => ∀ x, S.inBound x → orig x = mutant x

/-- Concrete two-stage classifier (concrete pre-pass + bounded CBMC check):
    - If `mutant` violates a law -> `caught`
    - Else if there exists a bounded input `x` with `orig x ≠ mutant x` -> `gap`
    - Else -> `equivalent` -/
noncomputable def classifyMutant {Input Output : Type} [DecidableEq Output]
    (S : LawSpec Input Output) (orig mutant : Input → Output)
    [Decidable (S.lawsHold mutant)]
    [Decidable (∃ x, S.inBound x ∧ orig x ≠ mutant x)] : SpecVerdict :=
  if ¬ S.lawsHold mutant then .caught
  else if ∃ x, S.inBound x ∧ orig x ≠ mutant x then .gap
  else .equivalent

/-- **Theorem 4 (Law Mutation Is Honest):**
The two-stage classifier (`caught` / `gap` / `equivalent`) always produces a
verdict that is semantically sound with respect to `S.inBound` and `S.lawsHold`. -/
theorem law_mutation_is_honest {Input Output : Type} [DecidableEq Output]
    (S : LawSpec Input Output) (orig mutant : Input → Output)
    [Decidable (S.lawsHold mutant)]
    [Decidable (∃ x, S.inBound x ∧ orig x ≠ mutant x)] :
    VerdictSound S orig mutant (classifyMutant S orig mutant) := by
  unfold classifyMutant
  split
  · rename_i hfail
    exact hfail
  · rename_i hpass
    have hholds : S.lawsHold mutant := Classical.byContradiction hpass
    split
    · rename_i hdiff
      exact ⟨hholds, hdiff⟩
    · rename_i hnodiff
      intro x hx
      exact Classical.byContradiction fun hne => hnodiff ⟨x, hx, hne⟩

end Carat
