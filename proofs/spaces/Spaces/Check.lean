import Std.Data.HashMap
import Spaces.Model

/-!
# What must hold, and a search over every reachable state

Breadth-first, so each counterexample found is a shortest one.
-/
namespace Spaces

/-- Every edit kept somewhere durable: the file, the outbox, `rejected/`,
or the server's head (which, merging by union, holds everything it got). -/
def durable (s : State) : Text :=
  let d := s.disk
  let parts := d.file.toList ++ d.outbox.map (·.text) ++ d.rejected.map (·.text) ++ [s.server.headText]
  parts.foldl union []

inductive Kind where
  /-- An edit that reached the disk is nowhere durable any more. -/
  | loss
  /-- An edit the editor was told is saved is nowhere durable. -/
  | acked
  /-- Nothing pending, the file differs from the server, and no pull will
  ever fix it. -/
  | stuck
  /-- An entry is sent on a commit whose text is not the text it started from,
  though the server has that text. -/
  | wrongBase
  /-- An entry starts from a text the server never had, so no base is right. -/
  | unknownBase
  deriving DecidableEq, Hashable, Repr

def Kind.describe : Kind → String
  | .loss => "an edit on disk is lost"
  | .acked => "a Saved edit is lost"
  | .stuck => "the copy differs from the server and no pull will fix it"
  | .wrongBase => "an edit is sent on the wrong base"
  | .unknownBase => "an edit starts from a text the server never had"

def allKinds : List Kind := [.loss, .acked, .stuck, .wrongBase, .unknownBase]

/-- The next pull would bring the server's version into the file. -/
def pullFixes (s : State) : Bool :=
  let d := s.disk
  let listed := match (if d.resync then none else d.head) with
    | none => true
    | some c => s.server.text c != s.server.headText
  listed && (d.blob != some s.server.headText || d.file.isNone)

def stateProblems (s : State) : List Kind :=
  let quiet := s.disk.outbox.isEmpty && s.saving.isNone && s.sync == .idle
  (if !subset s.acked (durable s) then [.acked] else []) ++
  (if quiet && s.disk.file != some s.server.headText && !pullFixes s then [.stuck] else [])

def stepProblems (s : State) (label : String) (s' : State) : List Kind :=
  let loss :=
    if label != "save: the file write fails, the entry is undone" && !subset (durable s) (durable s')
    then [Kind.loss] else []
  let base :=
    if label == "sync: freeze and send the first entry" then
      match s'.disk.outbox.head? with
      | some e =>
        -- Right: a commit with the text it started from, or, when it started
        -- from a refused entry, that entry's base.
        let right := match e.base with
          | some c => s'.server.hist[c]? == some e.frm ||
                      s'.disk.rejected.any (fun r => r.text == e.frm && r.base == some c)
          | none => false
        if right then [] else if s'.server.hist.contains e.frm then [Kind.wrongBase] else [Kind.unknownBase]
      | none => []
    else []
  loss ++ base

/-- A counterexample: the steps from the start, each with the state after it. -/
abbrev Trace := List (String × State)

structure Result where
  states : Nat
  found : List (Kind × Trace)

def pathTo (parents : Std.HashMap State (Option (String × State))) (s : State) : Trace := Id.run do
  let mut acc : Trace := []
  let mut cur := s
  for _ in [0:10000] do
    match parents[cur]? with
    | some (some (l, p)) =>
      acc := (l, cur) :: acc
      cur := p
    | _ => break
  return acc

def explore (fx : Fixes) (b : Budget) : Result := Id.run do
  let start := initial b
  let mut parents : Std.HashMap State (Option (String × State)) := Std.HashMap.emptyWithCapacity 1024
  parents := parents.insert start none
  let mut queue : Array State := #[start]
  let mut i := 0
  let mut found : List (Kind × Trace) := []
  let seen (k : Kind) (f : List (Kind × Trace)) := f.any (·.1 == k)
  while h : i < queue.size do
    let s := queue[i]
    i := i + 1
    for (l, s') in next fx s do
      for k in stepProblems s l s' do
        if !seen k found then
          found := found ++ [(k, pathTo parents s ++ [(l, s')])]
      if !parents.contains s' then
        parents := parents.insert s' (some (l, s))
        queue := queue.push s'
        for k in stateProblems s' do
          if !seen k found then
            found := found ++ [(k, pathTo parents s')]
  return { states := queue.size, found }

/-! ## Printing -/

def showText (t : Text) : String := "{" ++ ", ".intercalate (t.map toString) ++ "}"

def showOpt (t : Option Text) : String := t.elim "none" showText

def showEntry (e : Entry) : String :=
  s!"#{e.cid} {showText e.text}" ++ (if e.sent then s!" sent on {e.base.elim "?" toString}" else " unsent")
    ++ s!" (from {showText e.frm})"

def showState (s : State) : String :=
  let d := s.disk
  let outbox := if d.outbox.isEmpty then "empty" else ", ".intercalate (d.outbox.map showEntry)
  let rejected := if d.rejected.isEmpty then "" else
    s!" · rejected {", ".intercalate (d.rejected.map (fun e => showText e.text))}"
  let editor := match s.ed with
    | none => "closed"
    | some e => s!"read {showText e.opened}, shows {showText e.text}"
  s!"file {showOpt d.file} · outbox {outbox}{rejected} · state head {d.head.elim "none" toString}, blob {showOpt d.blob}, base {d.base.elim "none" toString}{if d.resync then ", resync" else ""} · server head {s.server.head} = {showText s.server.headText} · editor {editor}"

def showTrace (t : Trace) : String :=
  "\n".intercalate (t.map (fun (l, s) => s!"  {l}\n      {showState s}"))

end Spaces
