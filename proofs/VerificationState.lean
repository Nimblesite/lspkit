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
4. A late result is accepted exactly when its document was neither edited nor forgotten since
   the run began (`accepted_iff_not_superseded`), and edits alone store nothing.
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

/-- What can happen to one document while a run of it is in flight. `other` is any change to
another document: it only moves the store's shared clock. -/
inductive DocEvent where
  | begin
  | edit
  | forget
  | other
  deriving DecidableEq, Repr

/-- One document in `VerifyStore`: the store's clock and the document's generation, if tracked. -/
structure DocClock where
  clock : Nat
  entry : Option Nat
  deriving DecidableEq, Repr

/-- `VerifyStore::{begin_run, mark_stale, forget_document}`. -/
def DocClock.step (s : DocClock) : DocEvent → DocClock
  | .begin => match s.entry with
    | some _ => s
    | none => { clock := s.clock + 1, entry := some (s.clock + 1) }
  | .edit => match s.entry with
    | some _ => { clock := s.clock + 1, entry := some (s.clock + 1) }
    | none => s
  | .forget => { clock := s.clock + 1, entry := none }
  | .other => { clock := s.clock + 1, entry := s.entry }

/-- `VerifyStore::record_report`: a result counts only for the generation its run began with. -/
def DocClock.accepts (s : DocClock) (run : Nat) : Bool := s.entry == some run

/-- An edited or forgotten document no longer matches what the run read. -/
def DocEvent.supersedes (e : DocEvent) : Bool := e == .edit || e == .forget

/-- No generation is ever handed out twice, so a retired run stays retired. -/
theorem retired_stays_retired (events : List DocEvent) (s : DocClock) (run : Nat)
    (past : run ≤ s.clock) (gone : s.entry ≠ some run) :
    (events.foldl DocClock.step s).accepts run = false := by
  induction events generalizing s with
  | nil => simpa [DocClock.accepts] using gone
  | cons e rest ih =>
    apply ih
    · cases e <;> cases h : s.entry <;> simp [DocClock.step, h] <;> omega
    · cases e <;> cases h : s.entry <;> simp_all [DocClock.step] <;> omega

/-- A result is accepted exactly when the document was neither edited nor forgotten since its
run began, whatever else happened: no old proof comes back and no good result is lost. -/
theorem accepted_iff_not_superseded (events : List DocEvent) (s : DocClock) (run : Nat)
    (past : run ≤ s.clock) (began : s.entry = some run) :
    (events.foldl DocClock.step s).accepts run = !(events.any DocEvent.supersedes) := by
  induction events generalizing s with
  | nil => simp [DocClock.accepts, began]
  | cons e rest ih =>
    cases e with
    | begin => simpa [DocClock.step, began, DocEvent.supersedes] using ih s past began
    | other =>
      simpa [DocEvent.supersedes] using
        ih (s.step .other) (by simp [DocClock.step]; omega) (by simp [DocClock.step, began])
    | edit =>
      simpa [DocEvent.supersedes] using
        retired_stays_retired rest (s.step .edit) run
          (by simp [DocClock.step, began]; omega) (by simp [DocClock.step, began]; omega)
    | forget =>
      simpa [DocEvent.supersedes] using
        retired_stays_retired rest (s.step .forget) run
          (by simp [DocClock.step]; omega) (by simp [DocClock.step])

/-- Editing a document nobody verified stores nothing, however often it is edited. -/
theorem edits_alone_track_nothing (n : Nat) (s : DocClock) (h : s.entry = none) :
    (List.replicate n DocEvent.edit).foldl DocClock.step s = s := by
  induction n with
  | zero => rfl
  | succ n ih => simpa [List.replicate_succ, DocClock.step, h] using ih

/-- [LSP-VERIFY-GENERIC] Each occurrence enters exactly one branch, including repeats. -/
theorem explorer_partition (rows : List α) (linked : α → Bool) :
    (rows.filter linked).length + (rows.filter (fun row => !linked row)).length = rows.length := by
  induction rows with
  | nil => rfl
  | cons head tail ih =>
    cases h : linked head <;> simp [List.filter, h] <;> omega

/-- Whether a report lists a declaration. Mirrors `is_guarantee` in `adapters/statement.rs`
    ([LSP-VERIFY-GENERIC-WORDS]). -/
def listed (definition : Bool) (v : Verdict) : Bool := !(definition && v == .proved)

theorem every_promise_is_listed (v : Verdict) : listed false v = true := by
  simp [listed]

theorem only_proved_definitions_are_unlisted (definition : Bool) (v : Verdict) :
    listed definition v = false ↔ definition = true ∧ v = .proved := by
  cases definition <;> simp [listed]

/-- A report's verdict and rows once a failure is always listed. Mirrors
    `current_file_report` in `adapters/mod.rs` ([LSP-VERIFY-GENERIC-FAILED]). -/
def withFailure (file : Verdict) (rows : List Verdict) : List Verdict :=
  if file = .failed ∧ .failed ∉ rows then rows ++ [.failed] else rows

theorem failed_file_lists_a_failure (rows : List Verdict) :
    .failed ∈ withFailure .failed rows := by
  by_cases h : Verdict.failed ∈ rows <;> simp [withFailure, h]

theorem no_failure_is_invented (file : Verdict) (rows : List Verdict) (h : file ≠ .failed) :
    withFailure file rows = rows := by
  simp [withFailure, h]

/-- A row's verdict and freshness. -/
abbrev Shown := Verdict × Freshness

/-- The project's row that accounts for `row`, if any: the first, when `row` is merely
    proved, and otherwise one that says the same. Mirrors the search in `drop_repeats`. -/
def account (row : Shown) (said : List Shown) : Option Shown :=
  said.find? (fun other => isEffectiveProved row.1 row.2 || other == row)

/-- The rows of a file's own check left beside a project's rows at the same place.
    Mirrors `drop_repeats` in `state.rs` ([LSP-VERIFY-GENERIC-ONCE]). -/
def dropRepeats : List Shown → List Shown → List Shown
  | [], _ => []
  | row :: rest, said =>
    match account row said with
    | some other => dropRepeats rest (said.erase other)
    | none => row :: dropRepeats rest said

/-- A row that is not merely proved is still there, here or word for word in the project's. -/
theorem repeats_lose_nothing (own said : List Shown) (row : Shown) (h : row ∈ own)
    (news : isEffectiveProved row.1 row.2 = false) :
    row ∈ dropRepeats own said ∨ row ∈ said := by
  induction own generalizing said with
  | nil => contradiction
  | cons head tail ih =>
    cases found : account head said with
    | none =>
      rcases List.mem_cons.mp h with rfl | ht
      · exact Or.inl (by simp [dropRepeats, found])
      · rcases ih said ht with hd | he
        · exact Or.inl (by simp [dropRepeats, found, hd])
        · exact Or.inr he
    | some other =>
      rcases List.mem_cons.mp h with rfl | ht
      · have same := List.find?_some found
        have there := List.mem_of_find?_eq_some found
        simp [news] at same
        exact Or.inr (same ▸ there)
      · rcases ih (said.erase other) ht with hd | he
        · exact Or.inl (by simpa [dropRepeats, found] using hd)
        · exact Or.inr (List.mem_of_mem_erase he)

/-- Every promise is still counted: a repeat goes only against a row that stands for it. -/
theorem repeats_keep_the_count (own said : List Shown) :
    own.length ≤ (dropRepeats own said).length + said.length := by
  induction own generalizing said with
  | nil => simp
  | cons head tail ih =>
    cases found : account head said with
    | none =>
      have rest := ih said
      simp only [dropRepeats, found, List.length_cons]
      omega
    | some other =>
      have there := List.mem_of_find?_eq_some found
      have shorter := List.length_erase_of_mem there
      have some := List.length_pos_of_mem there
      have rest := ih (said.erase other)
      simp only [dropRepeats, found, List.length_cons]
      omega

/-- Nothing is invented: every row left was in the file's own check. -/
theorem repeats_invent_nothing (own said : List Shown) :
    ∀ row ∈ dropRepeats own said, row ∈ own := by
  induction own generalizing said with
  | nil => simp [dropRepeats]
  | cons head tail ih =>
    intro row h
    cases found : account head said with
    | none =>
      simp only [dropRepeats, found, List.mem_cons] at h
      rcases h with rfl | h
      · simp
      · exact List.mem_cons_of_mem _ (ih said row h)
    | some other =>
      simp only [dropRepeats, found] at h
      exact List.mem_cons_of_mem _ (ih _ row h)

/-- Only a current proof with an intact link can give the source a green badge. -/
def sourceCheck (v : Verdict) (f : Freshness) (linked drifted matchesRevision : Bool) : Bool :=
  isEffectiveProved v f && linked && !drifted && matchesRevision

theorem sourceCheck_iff (v : Verdict) (f : Freshness) (linked drifted matchesRevision : Bool) :
    sourceCheck v f linked drifted matchesRevision = true ↔
      v = .proved ∧ f = .current ∧ linked = true ∧ drifted = false ∧ matchesRevision = true := by
  cases v <;> cases f <;> simp [sourceCheck, isEffectiveProved, and_assoc]

end LspVerify.VerificationState
