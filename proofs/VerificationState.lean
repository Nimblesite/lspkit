/-!
Formal model of `lspkit_server::verify`'s verifier-neutral verification state machine
([LSP-VERIFY-PROOFS], [LSP-VERIFY-VERDICT], [LSP-VERIFY-FRESHNESS]).

Bound to the Rust implementation in `crates/lspkit-server/src/verify` via the conformance
table emitted by `proofs/VerificationStateTable.lean` (every 32-input
`classifyObligation` case and every verdict/freshness multiset up to size 3).

Proves:
1. Soundness of `classifyObligation`: any unsolved hole (`?`, `sorry`, `admit`),
   custom axiom dependency, axiom declaration, or `outOfFuel` never classifies
   as `proved`, and `outOfFuel` classifies as `unknown .outOfFuel` (never a
   fourth verdict).
2. Commutative, associative, soundness-first `aggregateVerdicts`: an empty list
   never aggregates to `proved`; any `failed` dominates; any `unknown` prevents
   `proved`; a list aggregates to `proved` iff it is non-empty and every element
   is `proved`.
3. Separation of `Verdict` and `Freshness`: `stale` and `running` verdicts are
   never effectively proved (`isEffectiveProved v f = true ↔ v = .proved ∧ f = .current`).
4. Monotonic generation guard and immediate staleness on edit (`applyResult`,
   `markStaleOnEdit`).
-/

namespace LspVerify.VerificationState

set_option warningAsError true

/-- Why an obligation has verdict `unknown`. Mirrors `UnknownReason` in `docs/models/verify.td`. -/
inductive UnknownReason where
  | missingEvidence
  | hole
  | axiomDependency
  | outOfFuel
  | timeout
  | unsupported
  | toolError
  deriving DecidableEq, Repr

/-- Soundness-first verification verdict. Mirrors `Verdict` in `docs/models/verify.td`. -/
inductive Verdict where
  | proved
  | failed
  | unknown (reason : UnknownReason)
  deriving DecidableEq, Repr

/-- Lifecycle freshness, kept separate from `Verdict`. Mirrors `Freshness` in `docs/models/verify.td`. -/
inductive Freshness where
  | current
  | running
  | stale
  deriving DecidableEq, Repr

/-- Classify one obligation from 5 checker facts (32 combinations). -/
def classifyObligation
    (accepted hasHole outOfFuel hasAxiomDep isAxiom : Bool) : Verdict :=
  if !accepted then
    if outOfFuel then .unknown .outOfFuel
    else if hasHole then .unknown .hole
    else .failed
  else if hasHole then
    .unknown .hole
  else if hasAxiomDep || isAxiom then
    .unknown .axiomDependency
  else
    .proved

theorem classify_hole_never_proved
    (accepted outOfFuel hasAxiomDep isAxiom : Bool) :
    classifyObligation accepted true outOfFuel hasAxiomDep isAxiom ≠ .proved := by
  cases accepted <;> cases outOfFuel <;> cases hasAxiomDep <;> cases isAxiom <;> decide

theorem classify_axiom_dep_never_proved
    (accepted hasHole outOfFuel isAxiom : Bool) :
    classifyObligation accepted hasHole outOfFuel true isAxiom ≠ .proved := by
  cases accepted <;> cases hasHole <;> cases outOfFuel <;> cases isAxiom <;> decide

theorem classify_axiom_decl_never_proved
    (accepted hasHole outOfFuel hasAxiomDep : Bool) :
    classifyObligation accepted hasHole outOfFuel hasAxiomDep true ≠ .proved := by
  cases accepted <;> cases hasHole <;> cases outOfFuel <;> cases hasAxiomDep <;> decide

theorem classify_outOfFuel_is_unknown
    (hasHole hasAxiomDep isAxiom : Bool) :
    classifyObligation false hasHole true hasAxiomDep isAxiom = .unknown .outOfFuel := by
  cases hasHole <;> cases hasAxiomDep <;> cases isAxiom <;> decide

/-- Deterministic total priority over `UnknownReason` (smaller number wins). -/
def unknownPriority : UnknownReason → Nat
  | .timeout => 0
  | .outOfFuel => 1
  | .hole => 2
  | .axiomDependency => 3
  | .missingEvidence => 4
  | .toolError => 5
  | .unsupported => 6

/-- Combine two unknown reasons by priority (commutative, associative, idempotent). -/
def pickUnknownReason (a b : UnknownReason) : UnknownReason :=
  if unknownPriority a ≤ unknownPriority b then a else b

theorem pickUnknownReason_comm (a b : UnknownReason) :
    pickUnknownReason a b = pickUnknownReason b a := by
  cases a <;> cases b <;> decide

theorem pickUnknownReason_assoc (a b c : UnknownReason) :
    pickUnknownReason (pickUnknownReason a b) c = pickUnknownReason a (pickUnknownReason b c) := by
  cases a <;> cases b <;> cases c <;> decide

/-- Soundness-first semilattice join over two verdicts. -/
def combineVerdict (a b : Verdict) : Verdict :=
  match a, b with
  | .failed, _ => .failed
  | _, .failed => .failed
  | .unknown ra, .unknown rb => .unknown (pickUnknownReason ra rb)
  | .unknown r, .proved => .unknown r
  | .proved, .unknown r => .unknown r
  | .proved, .proved => .proved

theorem combineVerdict_comm (a b : Verdict) :
    combineVerdict a b = combineVerdict b a := by
  cases a with
  | proved => cases b <;> rfl
  | failed => cases b <;> rfl
  | unknown ra =>
    cases b with
    | proved => rfl
    | failed => rfl
    | unknown rb => simp [combineVerdict, pickUnknownReason_comm]

theorem combineVerdict_assoc (a b c : Verdict) :
    combineVerdict (combineVerdict a b) c = combineVerdict a (combineVerdict b c) := by
  cases a with
  | proved =>
    cases b with
    | proved => cases c <;> rfl
    | failed => cases c <;> rfl
    | unknown rb => cases c <;> rfl
  | failed => cases b <;> cases c <;> rfl
  | unknown ra =>
    cases b with
    | proved => cases c <;> rfl
    | failed => cases c <;> rfl
    | unknown rb =>
      cases c with
      | proved => rfl
      | failed => rfl
      | unknown rc => simp [combineVerdict, pickUnknownReason_assoc]

theorem combineVerdict_failed_left (b : Verdict) :
    combineVerdict .failed b = .failed := by
  cases b <;> rfl

theorem combineVerdict_failed_right (a : Verdict) :
    combineVerdict a .failed = .failed := by
  cases a <;> rfl

theorem combineVerdict_unknown_not_proved_left (r : UnknownReason) (b : Verdict) :
    combineVerdict (.unknown r) b ≠ .proved := by
  cases b <;> simp [combineVerdict]

theorem combineVerdict_eq_proved_iff (a b : Verdict) :
    combineVerdict a b = .proved ↔ a = .proved ∧ b = .proved := by
  cases a <;> cases b <;> simp [combineVerdict]

/-- Aggregate a list of obligation verdicts into one file or workspace verdict. -/
def aggregateVerdicts (xs : List Verdict) : Verdict :=
  match xs with
  | [] => .unknown .missingEvidence
  | v :: rest => rest.foldl combineVerdict v

private theorem foldl_combine_failed (xs : List Verdict) :
    xs.foldl combineVerdict .failed = .failed := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    simp [List.foldl, combineVerdict_failed_left, ih]

private theorem foldl_combine_mem_failed (init : Verdict) (xs : List Verdict)
    (h : Verdict.failed ∈ xs) :
    xs.foldl combineVerdict init = .failed := by
  induction xs generalizing init with
  | nil => contradiction
  | cons x rest ih =>
    simp only [List.foldl]
    cases List.mem_cons.mp h with
    | inl hx =>
      subst hx
      rw [combineVerdict_failed_right]
      exact foldl_combine_failed rest
    | inr hrest =>
      exact ih (combineVerdict init x) hrest

private theorem foldl_combine_eq_proved_iff (init : Verdict) (xs : List Verdict) :
    xs.foldl combineVerdict init = .proved ↔ init = .proved ∧ ∀ v ∈ xs, v = .proved := by
  induction xs generalizing init with
  | nil => simp [List.foldl]
  | cons x rest ih =>
    simp only [List.foldl, ih, combineVerdict_eq_proved_iff, List.mem_cons]
    constructor
    · rintro ⟨⟨hi, hx⟩, hrest⟩
      refine ⟨hi, fun v hv => ?_⟩
      cases hv with
      | inl heq => exact heq ▸ hx
      | inr hm => exact hrest v hm
    · rintro ⟨hi, hall⟩
      exact ⟨⟨hi, hall x (Or.inl rfl)⟩, fun v hv => hall v (Or.inr hv)⟩

theorem aggregateVerdicts_empty_not_proved :
    aggregateVerdicts [] ≠ .proved := by
  decide

theorem aggregateVerdicts_failed_if_any_failed (xs : List Verdict) (h : Verdict.failed ∈ xs) :
    aggregateVerdicts xs = .failed := by
  cases xs with
  | nil => contradiction
  | cons x rest =>
    simp only [aggregateVerdicts]
    cases List.mem_cons.mp h with
    | inl hx =>
      subst hx
      exact foldl_combine_failed rest
    | inr hrest =>
      exact foldl_combine_mem_failed x rest hrest

theorem aggregateVerdicts_proved_iff_all_proved (xs : List Verdict) :
    aggregateVerdicts xs = .proved ↔ xs ≠ [] ∧ ∀ v ∈ xs, v = .proved := by
  cases xs with
  | nil =>
    simp [aggregateVerdicts]
  | cons x rest =>
    simp only [aggregateVerdicts, ne_eq, reduceCtorEq, not_false_eq_true, true_and,
      foldl_combine_eq_proved_iff, List.mem_cons]
    constructor
    · rintro ⟨hx, hrest⟩ v hv
      cases hv with
      | inl heq => exact heq ▸ hx
      | inr hm => exact hrest v hm
    · intro hall
      exact ⟨hall x (Or.inl rfl), fun v hv => hall v (Or.inr hv)⟩

theorem aggregateVerdicts_unknown_prevents_proved
    (xs : List Verdict) (r : UnknownReason) (h : Verdict.unknown r ∈ xs) :
    aggregateVerdicts xs ≠ .proved := by
  intro hproved
  have hall := (aggregateVerdicts_proved_iff_all_proved xs).mp hproved
  have heq := hall.2 (.unknown r) h
  contradiction

/-- Soundness-first freshness join (`running > stale > current`). -/
def combineFreshness (a b : Freshness) : Freshness :=
  match a, b with
  | .running, _ => .running
  | _, .running => .running
  | .stale, _ => .stale
  | _, .stale => .stale
  | .current, .current => .current

theorem combineFreshness_comm (a b : Freshness) :
    combineFreshness a b = combineFreshness b a := by
  cases a <;> cases b <;> rfl

theorem combineFreshness_assoc (a b c : Freshness) :
    combineFreshness (combineFreshness a b) c = combineFreshness a (combineFreshness b c) := by
  cases a <;> cases b <;> cases c <;> rfl

/-- Aggregate freshness across obligations or files (`[]` is `stale`, never `current`). -/
def aggregateFreshness (xs : List Freshness) : Freshness :=
  match xs with
  | [] => .stale
  | f :: rest => rest.foldl combineFreshness f

/-- A verdict counts as currently proved ONLY when `verdict = proved` AND `freshness = current`. -/
def isEffectiveProved (v : Verdict) (f : Freshness) : Bool :=
  (v == .proved) && (f == .current)

theorem stale_never_effectively_proved (v : Verdict) :
    isEffectiveProved v .stale = false := by
  cases v <;> simp [isEffectiveProved]

theorem running_never_effectively_proved (v : Verdict) :
    isEffectiveProved v .running = false := by
  cases v <;> simp [isEffectiveProved]

theorem effective_proved_iff (v : Verdict) (f : Freshness) :
    isEffectiveProved v f = true ↔ v = .proved ∧ f = .current := by
  cases v <;> cases f <;> simp [isEffectiveProved]

/-- Per-document tracked verification state with monotonic generation. -/
structure DocVerifyState where
  generation : Nat
  verdict : Verdict
  freshness : Freshness
  deriving DecidableEq, Repr

/-- Apply a verification result only when its generation is not older than current state. -/
def applyResult
    (cur : DocVerifyState)
    (resGen : Nat)
    (nextVerdict : Verdict)
    (nextFreshness : Freshness) : DocVerifyState :=
  if resGen < cur.generation then
    cur
  else
    { generation := resGen, verdict := nextVerdict, freshness := nextFreshness }

theorem applyResult_ignores_stale_generation
    (cur : DocVerifyState) (resGen : Nat) (v : Verdict) (f : Freshness)
    (h : resGen < cur.generation) :
    applyResult cur resGen v f = cur := by
  unfold applyResult
  simp [h]

theorem applyResult_monotone_generation
    (cur : DocVerifyState) (resGen : Nat) (v : Verdict) (f : Freshness) :
    cur.generation ≤ (applyResult cur resGen v f).generation := by
  unfold applyResult
  split
  · exact Nat.le_refl _
  · dsimp; omega

/-- Immediately retire freshness to `stale` when an edit advances the document generation. -/
def markStaleOnEdit (cur : DocVerifyState) (nextGen : Nat) : DocVerifyState :=
  { generation := max cur.generation nextGen
  , verdict := cur.verdict
  , freshness := .stale }

theorem markStaleOnEdit_retires_proved (cur : DocVerifyState) (nextGen : Nat) :
    isEffectiveProved (markStaleOnEdit cur nextGen).verdict
      (markStaleOnEdit cur nextGen).freshness = false := by
  exact stale_never_effectively_proved cur.verdict

theorem markStaleOnEdit_monotone_generation (cur : DocVerifyState) (nextGen : Nat) :
    cur.generation ≤ (markStaleOnEdit cur nextGen).generation := by
  simp [markStaleOnEdit, Nat.le_max_left]


/-- [LSP-VERIFY-GENERIC] Each occurrence enters exactly one branch, including repeats. -/
theorem explorer_partition (rows : List α) (linked : α → Bool) :
    (rows.filter linked).length + (rows.filter (fun row => !linked row)).length = rows.length := by
  induction rows with
  | nil => rfl
  | cons head tail ih =>
    cases h : linked head <;> simp [List.filter, h] <;> omega

/-- Only a current proof with an intact link can give the source a green badge. -/
def sourceCheck (v : Verdict) (f : Freshness) (linked drifted matchesRevision : Bool) : Bool :=
  isEffectiveProved v f && linked && !drifted && matchesRevision

theorem sourceCheck_iff (v : Verdict) (f : Freshness) (linked drifted matchesRevision : Bool) :
    sourceCheck v f linked drifted matchesRevision = true ↔
      v = .proved ∧ f = .current ∧ linked = true ∧ drifted = false ∧ matchesRevision = true := by
  cases v <;> cases f <;> simp [sourceCheck, isEffectiveProved, and_assoc]

end LspVerify.VerificationState
