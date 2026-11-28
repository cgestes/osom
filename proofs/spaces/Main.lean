import Spaces.Check

open Spaces

def budget : Budget :=
  { edits := 2, agent := 1, crash := 1, refuse := 1, lose := 1, fetchFail := 1, writeFail := 1 }

def all : Fixes := { replay := true, refusalOrder := true, versions := true, refusedBase := true }

def configs : List (String × Fixes) :=
  [ ("the code as it is", {}),
    ("+ replay the outbox on open", { replay := true }),
    ("+ save the resync flag first on a refusal", { replay := true, refusalOrder := true }),
    ("+ base looked up by version", { replay := true, refusalOrder := true, versions := true }),
    ("+ an edit on a refused one goes on its base", all) ]

def main (args : List String) : IO Unit := do
  let verbose := args.contains "--traces"
  for (name, fx) in configs do
    let r := explore fx budget
    IO.println s!"== {name}: {r.states} states"
    if r.found.isEmpty then IO.println "   no counterexample"
    for (k, t) in r.found do
      IO.println s!"   FOUND: {k.describe} ({t.length} steps)"
      if verbose || name == "the code as it is" then
        IO.println (showTrace t)
  -- Deeper, with every fix: more edits and more of each fault.
  for (name, b) in [("2 crashes", { budget with crash := 2 }), ("3 edits", { budget with edits := 3 }),
                    ("2 refusals, 2 lost messages", { budget with refuse := 2, lose := 2 }),
                    ("2 agent commits, 2 failed fetches", { budget with agent := 2, fetchFail := 2 })] do
    let r := explore all b
    IO.println s!"== every fix, {name}: {r.states} states"
    if r.found.isEmpty then IO.println "   no counterexample"
    for (k, t) in r.found do
      IO.println s!"   FOUND: {k.describe} ({t.length} steps)"
      IO.println (showTrace t)
