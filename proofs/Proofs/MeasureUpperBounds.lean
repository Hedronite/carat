import Proofs.DatumComposition

/-!
# Theorem 2: Measures Are Upper Bounds (Including Callbacks)

Formalizes Carat §4.2 and §17.5 Theorem 2:
When a function's measured cost, capability set, and concurrency tier merge both
direct call edges (`calls`) and function-pointer value references (`fn_refs`, e.g.
callbacks passed to `carat_par_for` or `qsort`) with datums at module boundaries,
any dynamic execution trace (including invoking any referenced callback) has actual
effect bounded above by the static `modularMeasure`.
-/

namespace Carat

/-- A program with both direct calls and callback (`fn_refs`) references. -/
structure CallbackProgram (Mod Fn Cap : Type) [DecidableEq Mod] where
  owner : Fn → Mod
  datum : Fn → Measure Cap
  direct : Fn → Measure Cap
  calls : Fn → List Fn
  fnRefs : Fn → List Fn

/-- Combined static edge list: direct calls plus all functions named as values. -/
def CallbackProgram.allEdges {Mod Fn Cap : Type} [DecidableEq Mod]
    (P : CallbackProgram Mod Fn Cap) (f : Fn) : List Fn :=
  P.calls f ++ P.fnRefs f

def CallbackProgram.toProgram {Mod Fn Cap : Type} [DecidableEq Mod]
    (P : CallbackProgram Mod Fn Cap) : Program Mod Fn Cap :=
  { owner := P.owner, datum := P.datum, direct := P.direct, calls := P.allEdges }

/-- A concrete dynamic execution step of length `n` starting at `f`:
    executes `f`'s direct effect and invokes a sublist of `calls f ++ fnRefs f`. -/
inductive ExecTrace {Mod Fn Cap : Type} [DecidableEq Mod] (P : CallbackProgram Mod Fn Cap) :
    Nat → Fn → Measure Cap → Prop where
  | base (f : Fn) : ExecTrace P 0 f (P.direct f)
  | step (n : Nat) (f : Fn) (chosen : List Fn)
      (hsub : chosen.Sublist (P.allEdges f))
      (childMeasures : Fn → Measure Cap)
      (hchild : ∀ g ∈ chosen, ExecTrace P n g (childMeasures g)) :
      ExecTrace P (n + 1) f (foldCalls (P.direct f) (chosen.map childMeasures))

theorem Bound.le_add_left (a b : Bound) : a ≤ Bound.add a b := by
  cases a <;> cases b <;> simp only [LE.le, Bound.le, Bound.add]
  exact Nat.le_add_right _ _

theorem Bound.le_add_right (a b : Bound) : b ≤ Bound.add a b := by
  cases a <;> cases b <;> simp only [LE.le, Bound.le, Bound.add]
  exact Nat.le_add_left _ _

theorem Tier.le_max_left (a b : Tier) : a ≤ Tier.max a b := by
  simp only [LE.le, Tier.le, Tier.max]
  split
  · assumption
  · exact Nat.le_refl _

theorem Tier.le_max_right (a b : Tier) : b ≤ Tier.max a b := by
  simp only [LE.le, Tier.le, Tier.max]
  split
  · exact Nat.le_refl _
  · rename_i h
    exact Nat.le_of_lt (Nat.lt_of_not_ge h)

theorem Measure.le_join_left {Cap : Type} (a b : Measure Cap) :
    a ≤ Measure.join a b := by
  refine ⟨Bound.le_add_left _ _, Bound.le_add_left _ _, Bound.le_add_left _ _,
    Bound.le_add_left _ _, Bound.le_add_left _ _, Bound.le_add_left _ _,
    Tier.le_max_left _ _, ?_, fun _ h => Or.inl h⟩
  intro h
  simp only [Measure.join, Bool.and_eq_true] at h
  exact h.1

theorem Measure.le_join_right {Cap : Type} (a b : Measure Cap) :
    b ≤ Measure.join a b := by
  refine ⟨Bound.le_add_right _ _, Bound.le_add_right _ _, Bound.le_add_right _ _,
    Bound.le_add_right _ _, Bound.le_add_right _ _, Bound.le_add_right _ _,
    Tier.le_max_right _ _, ?_, fun _ h => Or.inr h⟩
  intro h
  simp only [Measure.join, Bool.and_eq_true] at h
  exact h.2

theorem foldCalls_mono_base {Cap : Type} {b1 b2 : Measure Cap} (hb : b1 ≤ b2)
    (ms : List (Measure Cap)) : foldCalls b1 ms ≤ foldCalls b2 ms := by
  induction ms generalizing b1 b2 with
  | nil => exact hb
  | cons m ms ih =>
    simp only [foldCalls, List.foldl_cons]
    exact ih (Measure.join_le_join hb (Measure.le_refl m))

theorem foldCalls_sublist_le {Fn Cap : Type} (b1 b2 : Measure Cap)
    (sub sup : List Fn) (f1 f2 : Fn → Measure Cap)
    (hb : b1 ≤ b2) (hsub : sub.Sublist sup) (hle : ∀ x ∈ sub, f1 x ≤ f2 x) :
    foldCalls b1 (sub.map f1) ≤ foldCalls b2 (sup.map f2) := by
  induction hsub generalizing b1 b2 with
  | slnil => exact foldCalls_mono_base hb _
  | cons a _ ih =>
    simp only [foldCalls, List.map_cons, List.foldl_cons] at *
    exact ih b1 (Measure.join b2 (f2 a)) (Measure.le_trans hb (Measure.le_join_left b2 (f2 a))) hle
  | cons_cons a _ ih =>
    simp only [foldCalls, List.map_cons, List.foldl_cons] at *
    apply ih (Measure.join b1 (f1 a)) (Measure.join b2 (f2 a))
    · exact Measure.join_le_join hb (hle a (List.Mem.head _))
    · intro x hx
      exact hle x (List.Mem.tail a hx)

/-- **Theorem 2 (Measures Are Upper Bounds):**
If every module in `P.toProgram` passes modular checking (`∀ m, ModuleValid P.toProgram m`),
then any concrete execution trace `ExecTrace P n f eff` (including callbacks in `fnRefs`)
has `eff ≤ modularMeasure P.toProgram (P.owner f) n f ≤ P.datum f`. -/
theorem measures_are_upper_bounds {Mod Fn Cap : Type} [DecidableEq Mod]
    (P : CallbackProgram Mod Fn Cap)
    (hvalid : ∀ m, ModuleValid P.toProgram m) :
    ∀ n f eff, ExecTrace P n f eff →
      eff ≤ modularMeasure P.toProgram (P.owner f) n f ∧ eff ≤ P.datum f := by
  intro n
  induction n with
  | zero =>
    intro f eff htr
    cases htr with
    | base _ =>
      have hmod : P.direct f ≤ modularMeasure P.toProgram (P.owner f) 0 f := Measure.le_refl _
      exact ⟨hmod, hvalid (P.owner f) 0 f rfl⟩
  | succ n ih =>
    intro f eff htr
    cases htr with
    | step _ _ chosen hsub childMeasures hchild =>
      have hmod : foldCalls (P.direct f) (chosen.map childMeasures) ≤
          modularMeasure P.toProgram (P.owner f) (n + 1) f := by
        simp only [modularMeasure, CallbackProgram.toProgram]
        apply foldCalls_sublist_le (P.direct f) (P.direct f) chosen (P.allEdges f)
          childMeasures _ (Measure.le_refl _) hsub
        intro g hg
        have hih := ih g (childMeasures g) (hchild g hg)
        by_cases hown : P.owner g = P.owner f
        · simp only [hown, ↓reduceIte]
          rw [← hown]
          exact hih.1
        · simp only [hown, ↓reduceIte]
          exact hih.2
      exact ⟨hmod, Measure.le_trans hmod (hvalid (P.owner f) (n + 1) f rfl)⟩

end Carat
