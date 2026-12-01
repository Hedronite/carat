/-!
# Theorem 3: The Subset Cannot Forge

Formalizes Carat §17.5 Theorem 3:
In a model of the Carat subset allowlists (`ALLOW_KINDS`, `CAST_IMPLICIT`, `CAST_EXPLICIT`,
`CARAT-PRIV-001..005`, `CARAT-LINK-002`), no expression or initializer in module `here`
constructs or reads a value of another module `owner ≠ here`'s private type, except by
receiving it from a function owned by `owner`.
-/

namespace Carat

inductive ExprKind where
  | constructorCall (owner : Nat)   -- call to `owner`'s public constructor / grant
  | varRef (sourceOwner : Nat)      -- variable holding an already-obtained value
  | initList (targetOwner : Nat)    -- InitListExpr / ImplicitValueInitExpr (`CARAT-PRIV-002`)
  | castLaunder (fromOwner toOwner : Nat) -- non-implicit pointer cast (`CARAT-PRIV-003`)
  | ptrToInt                        -- `CARAT-ALLOW-002`
  | intToPtr                        -- `CARAT-ALLOW-002`
  | unionOverlay (fieldOwner : Nat) -- `CARAT-PRIV-005`
  | inlineAsm                       -- `CARAT-ALLOW-001`
  deriving DecidableEq, Repr

/-- An expression passes the Carat subset & privacy rules in module `here`. -/
def AllowedExpr (here : Nat) : ExprKind → Prop
  | .constructorCall _ => True
  | .varRef _ => True
  | .initList targetOwner => targetOwner = here
  | .castLaunder fromOwner toOwner => fromOwner = here ∧ toOwner = here
  | .ptrToInt => False
  | .intToPtr => False
  | .unionOverlay fieldOwner => fieldOwner = here
  | .inlineAsm => False

/-- Which owning module's private capability/type a well-typed expression can originate from. -/
def ValueOrigin : ExprKind → Option Nat
  | .constructorCall owner => some owner
  | .varRef sourceOwner => some sourceOwner
  | .initList targetOwner => some targetOwner
  | .castLaunder _ toOwner => some toOwner
  | .ptrToInt => none
  | .intToPtr => none
  | .unionOverlay fieldOwner => some fieldOwner
  | .inlineAsm => none

/-- **Theorem 3 (Subset Non-Forgery):**
If an expression `e` passes Carat's subset & privacy checks in module `here`
and produces a value of foreign private type `owner ≠ here`, then `e` must be
either a call to `owner`'s own API (`constructorCall owner`) or a reference to an
already-valid value (`varRef owner`). No initializer, cast, pointer-int conversion,
union overlay, or inline asm can forge a foreign private value. -/
theorem subset_cannot_forge (here owner : Nat) (hne : owner ≠ here) (e : ExprKind)
    (hallow : AllowedExpr here e) (horig : ValueOrigin e = some owner) :
    e = .constructorCall owner ∨ e = .varRef owner := by
  cases e with
  | constructorCall o =>
    simp [ValueOrigin] at horig
    subst horig
    exact Or.inl rfl
  | varRef o =>
    simp [ValueOrigin] at horig
    subst horig
    exact Or.inr rfl
  | initList t =>
    simp [AllowedExpr] at hallow
    simp [ValueOrigin] at horig
    exact absurd (horig.symm.trans hallow) hne
  | castLaunder f t =>
    simp [AllowedExpr] at hallow
    simp [ValueOrigin] at horig
    exact absurd (horig.symm.trans hallow.2) hne
  | ptrToInt => simp [AllowedExpr] at hallow
  | intToPtr => simp [AllowedExpr] at hallow
  | unionOverlay f =>
    simp [AllowedExpr] at hallow
    simp [ValueOrigin] at horig
    exact absurd (horig.symm.trans hallow) hne
  | inlineAsm => simp [AllowedExpr] at hallow

end Carat
