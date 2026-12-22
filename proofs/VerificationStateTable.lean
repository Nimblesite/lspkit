import VerificationState

/-!
Conformance table emitter for `LspVerify.VerificationState` ([LSP-VERIFY-PROOFS]).

Run via `lake env lean --run VerificationStateTable.lean` inside `proofs/` to
emit the canonical JSON table verified by `crates/lspkit-server` in CI:
- All 32 `classifyObligation` inputs (`Bool^5`).
- All unordered multisets up to size 3 over all 9 `Verdict` values (220 cases).
- All unordered multisets up to size 3 over all 3 `Freshness` values (20 cases).
- All 27 `(Verdict, Freshness)` pairs for `isEffectiveProved`.
- All 341 sequences of up to 4 `DocEvent`s after a run begins, and whether its result counts.
-/

open LspVerify.VerificationState

private def allBools : List Bool := [false, true]

private def allUnknownReasons : List UnknownReason :=
  [ .missingEvidence
  , .hole
  , .axiomDependency
  , .outOfFuel
  , .timeout
  , .unsupported
  , .toolError
  ]

private def allVerdicts : List Verdict :=
  [.proved, .failed] ++ allUnknownReasons.map Verdict.unknown

private def allFreshness : List Freshness :=
  [.current, .running, .stale]

private def reasonToJson : UnknownReason → String
  | .missingEvidence => "{\"kind\":\"MissingEvidence\"}"
  | .hole => "{\"kind\":\"Hole\"}"
  | .axiomDependency => "{\"kind\":\"AxiomDependency\"}"
  | .outOfFuel => "{\"kind\":\"OutOfFuel\"}"
  | .timeout => "{\"kind\":\"Timeout\"}"
  | .unsupported => "{\"kind\":\"Unsupported\"}"
  | .toolError => "{\"kind\":\"ToolError\"}"

private def verdictToJson : Verdict → String
  | .proved => "{\"kind\":\"Proved\"}"
  | .failed => "{\"kind\":\"Failed\"}"
  | .unknown r => "{\"kind\":\"Unknown\",\"reason\":" ++ reasonToJson r ++ "}"

private def freshnessToJson : Freshness → String
  | .current => "{\"kind\":\"Current\"}"
  | .running => "{\"kind\":\"Running\"}"
  | .stale => "{\"kind\":\"Stale\"}"

private def boolToJson : Bool → String
  | false => "false"
  | true => "true"

/-- Every non-decreasing tuple (unordered multiset) of length `k` drawn from `xs`. -/
private def multisetsOfSize {α : Type} : Nat → List α → List (List α)
  | 0, _ => [[]]
  | _ + 1, [] => []
  | k + 1, x :: rest =>
    (multisetsOfSize k (x :: rest)).map (fun ys => x :: ys) ++ multisetsOfSize (k + 1) rest

private def multisetsUpTo3 {α : Type} (xs : List α) : List (List α) :=
  multisetsOfSize 0 xs ++ multisetsOfSize 1 xs ++ multisetsOfSize 2 xs ++ multisetsOfSize 3 xs

private def joinComma (xs : List String) : String :=
  String.intercalate "," xs

private def classifyRows : List String :=
  allBools.flatMap fun accepted =>
    allBools.flatMap fun hasHole =>
      allBools.flatMap fun outOfFuel =>
        allBools.flatMap fun hasAxiomDep =>
          allBools.map fun isAxiom =>
            let out := classifyObligation accepted hasHole outOfFuel hasAxiomDep isAxiom
            "    {\"accepted\":" ++ boolToJson accepted
              ++ ",\"has_hole\":" ++ boolToJson hasHole
              ++ ",\"out_of_fuel\":" ++ boolToJson outOfFuel
              ++ ",\"has_axiom_dep\":" ++ boolToJson hasAxiomDep
              ++ ",\"is_axiom\":" ++ boolToJson isAxiom
              ++ ",\"verdict\":" ++ verdictToJson out ++ "}"

private def verdictAggRows : List String :=
  (multisetsUpTo3 allVerdicts).map fun ms =>
    let inputs := "[" ++ joinComma (ms.map verdictToJson) ++ "]"
    let out := aggregateVerdicts ms
    "    {\"inputs\":" ++ inputs ++ ",\"verdict\":" ++ verdictToJson out ++ "}"

private def freshnessAggRows : List String :=
  (multisetsUpTo3 allFreshness).map fun ms =>
    let inputs := "[" ++ joinComma (ms.map freshnessToJson) ++ "]"
    let out := aggregateFreshness ms
    "    {\"inputs\":" ++ inputs ++ ",\"freshness\":" ++ freshnessToJson out ++ "}"

private def effectiveRows : List String :=
  allVerdicts.flatMap fun v =>
    allFreshness.map fun f =>
      "    {\"verdict\":" ++ verdictToJson v
        ++ ",\"freshness\":" ++ freshnessToJson f
        ++ ",\"effective_proved\":" ++ boolToJson (isEffectiveProved v f) ++ "}"

private def allEvents : List (DocEvent × String) :=
  [(.begin, "begin"), (.edit, "edit"), (.forget, "forget"), (.other, "other")]

private def sequencesOf : Nat → List (List (DocEvent × String))
  | 0 => [[]]
  | n + 1 => allEvents.flatMap fun e => (sequencesOf n).map (e :: ·)

private def lateResultRows : List String :=
  ((List.range 5).flatMap sequencesOf).map fun events =>
    let began := DocClock.step { clock := 0, entry := none } .begin
    let out := ((events.map (·.1)).foldl DocClock.step began).accepts began.clock
    let names := events.map fun e => "\"" ++ e.2 ++ "\""
    "    {\"events\":[" ++ joinComma names ++ "],\"accepted\":" ++ boolToJson out ++ "}"

def main : IO Unit := do
  let doc :=
    "{\n"
      ++ "  \"classify_obligation\": [\n"
      ++ String.intercalate ",\n" classifyRows ++ "\n"
      ++ "  ],\n"
      ++ "  \"aggregate_verdicts\": [\n"
      ++ String.intercalate ",\n" verdictAggRows ++ "\n"
      ++ "  ],\n"
      ++ "  \"aggregate_freshness\": [\n"
      ++ String.intercalate ",\n" freshnessAggRows ++ "\n"
      ++ "  ],\n"
      ++ "  \"effective_proved\": [\n"
      ++ String.intercalate ",\n" effectiveRows ++ "\n"
      ++ "  ],\n"
      ++ "  \"late_results\": [\n"
      ++ String.intercalate ",\n" lateResultRows ++ "\n"
      ++ "  ]\n"
      ++ "}\n"
  IO.print doc
