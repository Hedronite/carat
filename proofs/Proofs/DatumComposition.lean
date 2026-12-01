/-!
# Theorem 1: The Datum Rule Composes

Formalizes Carat's Datum Rule (§1, §4.2, §17.5):
If every module's habit satisfies its datum when cross-module callees are
abstracted by their datums alone, then the composed whole program satisfies
every datum when every call is resolved to its true implementation measure.
Furthermore, editing a callee's habit without invalidating its own module's
datum preserves all callers in every other module.
-/

namespace Carat

/-- Bounded-or-unbounded natural count used by Carat cost axes (alloc, copy, guard, dispatch, sync, rc). -/
inductive Bound where
  | finite (n : Nat)
  | unbounded
  deriving DecidableEq, Repr

namespace Bound

def le (a b : Bound) : Prop :=
  match a, b with
  | _, .unbounded => True
  | .unbounded, .finite _ => False
  | .finite x, .finite y => x ≤ y

instance : LE Bound := ⟨le⟩

def add (a b : Bound) : Bound :=
  match a, b with
  | .unbounded, _ => .unbounded
  | _, .unbounded => .unbounded
  | .finite x, .finite y => .finite (x + y)

theorem le_refl (a : Bound) : a ≤ a := by
  cases a with
  | finite n => exact Nat.le_refl n
  | unbounded => trivial

theorem le_trans {a b c : Bound} (hab : a ≤ b) (hbc : b ≤ c) : a ≤ c := by
  cases a <;> cases b <;> cases c <;> simp only [LE.le, le] at hab hbc ⊢
  exact Nat.le_trans hab hbc

theorem add_le_add {a b c d : Bound} (hac : a ≤ c) (hbd : b ≤ d) : add a b ≤ add c d := by
  cases a <;> cases b <;> cases c <;> cases d <;> simp only [LE.le, le, add] at hac hbd ⊢ <;>
    first | trivial | exact hac | exact hbd | exact Nat.add_le_add hac hbd

end Bound

/-- Concurrency tier ordering: sequential < tasks < atomic. -/
inductive Tier where
  | sequential
  | tasks
  | atomic
  deriving DecidableEq, Repr

namespace Tier

def rank : Tier → Nat
  | .sequential => 0
  | .tasks => 1
  | .atomic => 2

def le (a b : Tier) : Prop := rank a ≤ rank b
instance : LE Tier := ⟨le⟩

def max (a b : Tier) : Tier :=
  if rank a ≤ rank b then b else a

theorem le_refl (a : Tier) : a ≤ a := Nat.le_refl (rank a)

theorem le_trans {a b c : Tier} (hab : a ≤ b) (hbc : b ≤ c) : a ≤ c :=
  Nat.le_trans hab hbc

theorem max_le_max {a b c d : Tier} (hac : a ≤ c) (hbd : b ≤ d) : max a b ≤ max c d := by
  simp only [LE.le, le, max] at *
  split <;> split
  · exact hbd
  · exact Nat.le_trans hbd (Nat.le_of_lt (Nat.lt_of_not_ge ‹_›))
  · exact Nat.le_trans hac ‹_›
  · exact hac

end Tier

/-- Carat's 6 cost axes + concurrency tier + stack boundedness + authority capabilities. -/
structure Measure (Cap : Type) where
  alloc : Bound
  copy : Bound
  dispatch : Bound
  sync : Bound
  guard : Bound
  rc : Bound
  tier : Tier
  stackBounded : Bool
  uses : Cap → Prop

namespace Measure

def le {Cap : Type} (a b : Measure Cap) : Prop :=
  a.alloc ≤ b.alloc ∧
  a.copy ≤ b.copy ∧
  a.dispatch ≤ b.dispatch ∧
  a.sync ≤ b.sync ∧
  a.guard ≤ b.guard ∧
  a.rc ≤ b.rc ∧
  a.tier ≤ b.tier ∧
  (b.stackBounded = true → a.stackBounded = true) ∧
  (∀ c, a.uses c → b.uses c)

instance {Cap : Type} : LE (Measure Cap) := ⟨le⟩

def join {Cap : Type} (a b : Measure Cap) : Measure Cap :=
  { alloc := Bound.add a.alloc b.alloc
  , copy := Bound.add a.copy b.copy
  , dispatch := Bound.add a.dispatch b.dispatch
  , sync := Bound.add a.sync b.sync
  , guard := Bound.add a.guard b.guard
  , rc := Bound.add a.rc b.rc
  , tier := Tier.max a.tier b.tier
  , stackBounded := a.stackBounded && b.stackBounded
  , uses := fun c => a.uses c ∨ b.uses c }

theorem le_refl {Cap : Type} (a : Measure Cap) : a ≤ a := by
  refine ⟨Bound.le_refl _, Bound.le_refl _, Bound.le_refl _, Bound.le_refl _,
    Bound.le_refl _, Bound.le_refl _, Tier.le_refl _, fun h => h, fun _ h => h⟩

theorem le_trans {Cap : Type} {a b c : Measure Cap} (hab : a ≤ b) (hbc : b ≤ c) : a ≤ c := by
  rcases hab with ⟨ha1, ha2, ha3, ha4, ha5, ha6, ha7, ha8, ha9⟩
  rcases hbc with ⟨hb1, hb2, hb3, hb4, hb5, hb6, hb7, hb8, hb9⟩
  refine ⟨Bound.le_trans ha1 hb1, Bound.le_trans ha2 hb2, Bound.le_trans ha3 hb3,
    Bound.le_trans ha4 hb4, Bound.le_trans ha5 hb5, Bound.le_trans ha6 hb6,
    Tier.le_trans ha7 hb7, fun hc => ha8 (hb8 hc), fun cap hc => hb9 cap (ha9 cap hc)⟩

theorem join_le_join {Cap : Type} {a b c d : Measure Cap} (hac : a ≤ c) (hbd : b ≤ d) :
    join a b ≤ join c d := by
  rcases hac with ⟨ha1, ha2, ha3, ha4, ha5, ha6, ha7, ha8, ha9⟩
  rcases hbc : hbd with ⟨hb1, hb2, hb3, hb4, hb5, hb6, hb7, hb8, hb9⟩
  refine ⟨Bound.add_le_add ha1 hb1, Bound.add_le_add ha2 hb2, Bound.add_le_add ha3 hb3,
    Bound.add_le_add ha4 hb4, Bound.add_le_add ha5 hb5, Bound.add_le_add ha6 hb6,
    Tier.max_le_max ha7 hb7, ?_, ?_⟩
  · intro h
    simp [join, Bool.and_eq_true] at h ⊢
    exact ⟨ha8 h.1, hb8 h.2⟩
  · intro cap hc
    rcases hc with hc | hc
    · exact Or.inl (ha9 cap hc)
    · exact Or.inr (hb9 cap hc)

end Measure

/-- A Carat program partitioned into modules, where each function has a datum ceiling,
    a direct local measure, and a list of callees (including callback references). -/
structure Program (Mod Fn Cap : Type) [DecidableEq Mod] where
  owner : Fn → Mod
  datum : Fn → Measure Cap
  direct : Fn → Measure Cap
  calls : Fn → List Fn

/-- Join a list of callee measures starting from a base measure. -/
def foldCalls {Cap : Type} (base : Measure Cap) (ms : List (Measure Cap)) : Measure Cap :=
  ms.foldl Measure.join base

theorem foldCalls_map_mono {Fn Cap : Type} (b1 b2 : Measure Cap) (f1 f2 : Fn → Measure Cap)
    (xs : List Fn) (hb : b1 ≤ b2) (hfs : ∀ x ∈ xs, f1 x ≤ f2 x) :
    foldCalls b1 (xs.map f1) ≤ foldCalls b2 (xs.map f2) := by
  induction xs generalizing b1 b2 with
  | nil => exact hb
  | cons x xs ih =>
    simp only [foldCalls, List.map_cons, List.foldl_cons] at *
    apply ih (Measure.join b1 (f1 x)) (Measure.join b2 (f2 x))
    · exact Measure.join_le_join hb (hfs x (List.Mem.head xs))
    · intro y hy
      exact hfs y (List.Mem.tail x hy)

/-- Whole-program bounded-depth measure: every call resolves to the callee's actual
    habit measure (never trusting the datum shortcut). -/
def wholeMeasure {Mod Fn Cap : Type} [DecidableEq Mod] (P : Program Mod Fn Cap) :
    Nat → Fn → Measure Cap
  | 0, f => P.direct f
  | n + 1, f => foldCalls (P.direct f) ((P.calls f).map (wholeMeasure P n))

/-- Modular per-module measure: intra-module calls recurse within the module, while
    cross-module calls read ONLY the callee's datum (`P.datum g`). -/
def modularMeasure {Mod Fn Cap : Type} [DecidableEq Mod] (P : Program Mod Fn Cap)
    (m : Mod) : Nat → Fn → Measure Cap
  | 0, f => P.direct f
  | n + 1, f =>
    foldCalls (P.direct f)
      ((P.calls f).map fun g =>
        if P.owner g = m then modularMeasure P m n g else P.datum g)

/-- A module `m` passes modular checking iff every function `f` owned by `m`
    has `modularMeasure P m n f ≤ P.datum f` for all depths `n`. -/
def ModuleValid {Mod Fn Cap : Type} [DecidableEq Mod] (P : Program Mod Fn Cap) (m : Mod) : Prop :=
  ∀ n f, P.owner f = m → modularMeasure P m n f ≤ P.datum f

/-- Every whole-program measure at depth `n` is bounded by the caller's own module's
    modular measure at depth `n`, assuming all modules are valid. -/
theorem wholeMeasure_le_modularMeasure {Mod Fn Cap : Type} [DecidableEq Mod] (P : Program Mod Fn Cap)
    (hvalid : ∀ m, ModuleValid P m) :
    ∀ n f, wholeMeasure P n f ≤ modularMeasure P (P.owner f) n f := by
  intro n
  induction n with
  | zero =>
    intro f
    exact Measure.le_refl _
  | succ n ih =>
    intro f
    simp only [wholeMeasure, modularMeasure]
    apply foldCalls_map_mono (P.direct f) (P.direct f) _ _ (P.calls f) (Measure.le_refl _)
    intro g _
    by_cases hown : P.owner g = P.owner f
    · simp only [hown, ↓reduceIte]
      rw [← hown]
      exact ih g
    · simp only [hown, ↓reduceIte]
      exact Measure.le_trans (ih g) (hvalid (P.owner g) n g rfl)

/-- **Theorem 1 (Datum Rule Composition):**
If every module in `P` passes modular checking (`∀ m, ModuleValid P m`), then in the
composed whole program every function's true whole-program measure is bounded by its datum. -/
theorem datum_rule_composes {Mod Fn Cap : Type} [DecidableEq Mod] (P : Program Mod Fn Cap)
    (hvalid : ∀ m, ModuleValid P m) :
    ∀ n f, wholeMeasure P n f ≤ P.datum f := fun n f =>
  Measure.le_trans (wholeMeasure_le_modularMeasure P hvalid n f) (hvalid (P.owner f) n f rfl)

/-- **Corollary (Habit-Edit Modularity):**
Editing a module `m₀`'s habit (its `direct` and `calls` for functions in `m₀`) without
changing any `datum` or `owner`, and while keeping `ModuleValid P' m₀`, preserves
`ModuleValid` for every other module `m ≠ m₀` and preserves `datum_rule_composes` globally. -/
theorem habit_edit_preserves_callers {Mod Fn Cap : Type} [DecidableEq Mod]
    (P P' : Program Mod Fn Cap) (m₀ : Mod)
    (howner : P'.owner = P.owner)
    (hdatum : P'.datum = P.datum)
    (hother_direct : ∀ f, P.owner f ≠ m₀ → P'.direct f = P.direct f)
    (hother_calls : ∀ f, P.owner f ≠ m₀ → P'.calls f = P.calls f)
    (hvalid_old : ∀ m, ModuleValid P m)
    (hvalid_new_m0 : ModuleValid P' m₀) :
    ∀ n f, wholeMeasure P' n f ≤ P'.datum f := by
  apply datum_rule_composes P'
  intro m
  by_cases hm : m = m₀
  · subst hm; exact hvalid_new_m0
  · intro n f hown
    have hmod_eq : ∀ k g, P'.owner g = m → modularMeasure P' m k g = modularMeasure P m k g := by
      intro k
      induction k with
      | zero =>
        intro g hg
        have hg' : P.owner g ≠ m₀ := by rw [← howner]; rw [hg]; exact hm
        simp [modularMeasure, hother_direct g hg']
      | succ k ihk =>
        intro g hg
        have hg' : P.owner g ≠ m₀ := by rw [← howner]; rw [hg]; exact hm
        simp only [modularMeasure, hother_direct g hg', hother_calls g hg', howner, hdatum]
        congr 1
        apply List.map_congr_left
        intro c _
        by_cases hc : P.owner c = m
        · simp only [hc, ↓reduceIte]
          exact ihk c (by rw [howner]; exact hc)
        · simp only [hc, ↓reduceIte]
    rw [hmod_eq n f hown, hdatum]
    exact hvalid_old m n f (by rw [← howner]; exact hown)

end Carat
