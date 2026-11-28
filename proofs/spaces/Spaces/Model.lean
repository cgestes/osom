/-!
# A model of the device's copy of a space (`crates/osom-hub/src/spaces.rs`)

One page, its copy on this Mac (`files/`, the outbox, `rejected/`,
`state.json`), the open editor, the background sync, and the server.

* Every durable write in the Rust code is one step here, so a crash can fall
  between any two of them. A crash wipes what is in memory (the editor, a
  save in progress, a sync in progress) and keeps the disk.
* Steps that hold the replica lock in Rust can't interleave with the other
  process's locked steps; unlocked steps (the network calls) can.
* A version of the page is the set of edits it holds. Edits are only ever
  added (by you or the agent), so "nothing is lost" means every edit that
  reached the disk stays somewhere durable.
* The server keeps every commit and merges by union (it never drops a side).
  Whether the base an edit is sent on is right is checked separately: the
  base must be a commit whose text is the text the edit started from.

`Fixes` switches on the proposed fixes one by one, so the checker can show
which fix removes which counterexample.
-/
namespace Spaces

/-- A version of the page: the edits it holds, sorted, without repeats. -/
abbrev Text := List Nat

def ins (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if x < y then x :: y :: ys else if x = y then y :: ys else y :: ins x ys

def union (a b : Text) : Text := b.foldl (fun acc x => ins x acc) a

def subset (a b : Text) : Bool := a.all (fun x => b.contains x)

/-- An outbox entry. -/
structure Entry where
  cid : Nat
  text : Text
  sent : Bool
  base : Option Nat
  /-- Ghost: the file's text when the entry was created, which the edits in
  it start from. The base it is sent on must be a commit with this text. -/
  frm : Text
  deriving DecidableEq, Hashable, Repr

/-- The copy on disk. -/
structure Disk where
  file : Option Text
  outbox : List Entry
  rejected : List Entry
  /-- `state.head`: the commit of the last complete pull. -/
  head : Option Nat
  /-- `state.blobs[page]`: the server version last pulled. -/
  blob : Option Text
  /-- `state.bases[page]`: the commit the next entry is sent on. -/
  base : Option Nat
  /-- Fix `versions`: the commit each version came from. -/
  versions : List (Text × Nat)
  resync : Bool
  deriving DecidableEq, Hashable, Repr

structure Server where
  /-- Every commit's text; the commit id is the index. -/
  hist : List Text
  head : Nat
  /-- `change_id` → the client commit made of it. -/
  seen : List (Nat × Nat)
  deriving DecidableEq, Hashable, Repr

def Server.text (s : Server) (c : Nat) : Text := s.hist.getD c []
def Server.headText (s : Server) : Text := s.text s.head

/-- The open editor: the version it read (its etag) and its text. -/
structure Editor where
  opened : Text
  text : Text
  deriving DecidableEq, Hashable, Repr

/-- How a failed file write puts the outbox back. -/
inductive Undo where
  | drop
  | restore (e : Entry)
  deriving DecidableEq, Hashable, Repr

/-- A save in progress (`Replica::edit`, under the lock). -/
inductive Saving where
  /-- Version checked; next: write the outbox entry. -/
  | queue (t : Text)
  /-- Entry written; next: write the file. -/
  | write (t : Text) (u : Undo)
  deriving DecidableEq, Hashable, Repr

inductive Reply where
  | ok (c : Nat)
  | refused
  | lost
  deriving DecidableEq, Hashable, Repr

/-- The background sync (`Replica::sync`). -/
inductive Sync where
  | idle
  /-- The entry is frozen and on its way (no lock). -/
  | sending (e : Entry)
  /-- The answer arrived; handling it takes the lock. -/
  | answered (e : Entry) (r : Reply)
  /-- Accepted: state saved, next remove the entry (locked). -/
  | accepted (e : Entry)
  /-- Refused: first and second of three writes done (locked). -/
  | refusing1 (e : Entry)
  | refusing2 (e : Entry)
  /-- `changes` answered with head `h`; `fetch`: the page must be fetched. -/
  | listed (h : Nat) (fetch : Bool)
  /-- Fetched (or nothing to fetch); applying takes the lock. -/
  | fetched (h : Nat) (t : Option Text)
  /-- Fix `versions`: the version noted, next write the file (locked). -/
  | noted (h : Nat) (t : Text)
  /-- File written (or skipped), next save the state (locked). -/
  | applied (h : Nat) (t : Option Text)
  deriving DecidableEq, Hashable, Repr

/-- How many faults and edits a run may use. -/
structure Budget where
  edits : Nat
  agent : Nat
  crash : Nat
  refuse : Nat
  lose : Nat
  fetchFail : Nat
  writeFail : Nat
  deriving DecidableEq, Hashable, Repr

structure State where
  disk : Disk
  server : Server
  ed : Option Editor
  saving : Option Saving
  sync : Sync
  nextId : Nat
  nextCid : Nat
  /-- Ghost: every edit the editor was told is saved. -/
  acked : Text
  budget : Budget
  deriving DecidableEq, Hashable, Repr

/-- Proposed fixes; all off is the code as it is. -/
structure Fixes where
  /-- Rebuild `files/` from the outbox when the copy opens. -/
  replay : Bool := false
  /-- On a refusal, save the resync flag before moving the entry. -/
  refusalOrder : Bool := false
  /-- Look the base up by the text the edit started from (version → commit). -/
  versions : Bool := false
  /-- An edit made on top of a refused one is sent on the refused one's base,
  so the server gets both (and refuses both if the content is the problem). -/
  refusedBase : Bool := false
  deriving Repr

def initial (b : Budget) : State where
  disk := { file := none, outbox := [], rejected := [], head := none, blob := none,
            base := none, versions := [], resync := false }
  server := { hist := [[0]], head := 0, seen := [] }
  ed := none
  saving := none
  sync := .idle
  nextId := 1
  nextCid := 1
  acked := []
  budget := b

/-- The sync is inside a locked section. -/
def Sync.locked : Sync → Bool
  | .accepted _ | .refusing1 _ | .refusing2 _ | .noted _ _ | .applied _ _ => true
  | _ => false

def lookupVersion (vs : List (Text × Nat)) (t : Text) : Option Nat :=
  (vs.reverse.find? (fun p => p.1 == t)).map (·.2)

/-- The base an unsent entry is given when it is frozen. -/
def baseFor (fx : Fixes) (d : Disk) (e : Entry) : Option Nat :=
  if e.base.isSome then e.base
  else if fx.versions then lookupVersion d.versions e.frm
  else d.base <|> d.head

def removeCid (cid : Nat) (es : List Entry) : List Entry := es.filter (·.cid != cid)

/-- Fix `refusedBase`: a text made on top of a refused entry maps to its base. -/
def refused (fx : Fixes) (d : Disk) (e : Entry) : Disk :=
  match fx.refusedBase, e.base with
  | true, some c => { d with versions := d.versions ++ [(e.text, c)] }
  | _, _ => d

/-- A save made on the open editor: the version check passed. -/
def saveDisk (d : Disk) : Disk :=
  { d with base := if d.base.isNone && d.head.isSome then d.head else d.base }

def editorSteps (s : State) : List (String × State) :=
  let d := s.disk
  let b := s.budget
  match s.ed with
  | none =>
    match d.file with
    | some t => [("open the page", { s with ed := some ⟨t, t⟩ })]
    | none => []
  | some e =>
    (if b.edits > 0 then
      [("type an edit", { s with ed := some { e with text := union e.text [s.nextId] }, nextId := s.nextId + 1,
                                 budget := { b with edits := b.edits - 1 } })] else []) ++
    (if s.saving.isNone then [("close the editor", { s with ed := none })] else []) ++
    (if s.saving.isNone && !s.sync.locked && e.text != e.opened && d.file == some e.opened then
      [("save", { s with disk := saveDisk d, saving := some (.queue e.text) })] else [])

/-- `queue`: fold into the newest entry when it is unsent, else add one. -/
def queueStep (s : State) (t : Text) : String × State :=
  let d := s.disk
  let fresh : Entry := { cid := s.nextCid, text := t, sent := false, base := none, frm := d.file.getD [] }
  let added := ("save: new outbox entry",
    { s with disk := { d with outbox := d.outbox ++ [fresh] }, nextCid := s.nextCid + 1,
             saving := some (.write t .drop) })
  match d.outbox.getLast? with
  | some last =>
    if last.sent then added
    else ("save: fold into the unsent entry",
      { s with disk := { d with outbox := d.outbox.dropLast ++ [{ last with text := t }] },
               saving := some (.write t (.restore last)) })
  | none => added

def undo (outbox : List Entry) : Undo → List Entry
  | .drop => outbox.dropLast
  | .restore e => outbox.dropLast ++ [e]

def savingSteps (s : State) : List (String × State) :=
  match s.saving with
  | none => []
  | some (.queue t) => [queueStep s t]
  | some (.write t u) =>
    ("save: write the file, Saved",
      { s with disk := { s.disk with file := some t }, saving := none, acked := union s.acked t,
               ed := s.ed.map (fun e => { e with opened := t }) }) ::
    (if s.budget.writeFail > 0 then
      [("save: the file write fails, the entry is undone",
        { s with disk := { s.disk with outbox := undo s.disk.outbox u }, saving := none,
                 budget := { s.budget with writeFail := s.budget.writeFail - 1 } })] else [])

/-- The server receives an entry. -/
def receive (s : State) (e : Entry) : List (String × State) :=
  let b := s.budget
  (if b.lose > 0 then
    [("network: the request is lost", { s with sync := .answered e .lost, budget := { b with lose := b.lose - 1 } })]
   else []) ++
  match s.server.seen.lookup e.cid with
  | some c => [("server: already has this change_id", { s with sync := .answered e (.ok c) })]
  | none =>
    let srv := s.server
    let c := srv.hist.length
    let srv' : Server := { hist := srv.hist ++ [e.text, union srv.headText e.text], head := c + 1,
                           seen := (e.cid, c) :: srv.seen }
    (if b.refuse > 0 then
      [("server: refuses", { s with sync := .answered e .refused, budget := { b with refuse := b.refuse - 1 } })]
     else []) ++
    [("server: accepts", { s with server := srv', sync := .answered e (.ok c) })] ++
    (if b.lose > 0 then
      [("server: accepts, the reply is lost",
        { s with server := srv', sync := .answered e .lost, budget := { b with lose := b.lose - 1 } })]
     else [])

def syncSteps (fx : Fixes) (s : State) : List (String × State) :=
  let d := s.disk
  let b := s.budget
  let lockFree := s.saving.isNone && !s.sync.locked
  match s.sync with
  | .idle =>
    match d.outbox with
    | e :: rest =>
      if !lockFree then []
      else if e.sent then [("sync: send the first entry again", { s with sync := .sending e })]
      else
        let e' := { e with sent := true, base := baseFor fx d e }
        [("sync: freeze and send the first entry",
          { s with disk := { d with outbox := e' :: rest }, sync := .sending e' })]
    | [] =>
      let since := if d.resync then none else d.head
      let listed := match since with
        | none => true
        | some c => s.server.text c != s.server.headText
      let fetch := listed && (d.blob != some s.server.headText || d.file.isNone)
      [("sync: ask for changes", { s with sync := .listed s.server.head fetch })]
  | .sending e => receive s e
  | .answered _ .lost => [("sync: no answer, try later", { s with sync := .idle })]
  | .answered e (.ok c) =>
    if !lockFree then []
    else
      let d' := if fx.versions then { d with base := some c, versions := d.versions ++ [(e.text, c)] }
                else { d with base := some c }
      [("sync: accepted, save the state", { s with disk := d', sync := .accepted e })]
  | .answered e .refused =>
    if !lockFree then []
    else
      let d' := if fx.refusalOrder then { refused fx d e with blob := none, resync := true }
                else { d with rejected := d.rejected ++ [e] }
      [("sync: refused, first write", { s with disk := d', sync := .refusing1 e })]
  | .accepted e =>
    [("sync: accepted, remove the entry", { s with disk := { d with outbox := removeCid e.cid d.outbox }, sync := .idle })]
  | .refusing1 e =>
    let d' := if fx.refusalOrder then { d with rejected := d.rejected ++ [e] }
              else { d with outbox := removeCid e.cid d.outbox }
    [("sync: refused, second write", { s with disk := d', sync := .refusing2 e })]
  | .refusing2 e =>
    let d' := if fx.refusalOrder then { d with outbox := removeCid e.cid d.outbox }
              else { refused fx d e with blob := none, resync := true }
    [("sync: refused, third write", { s with disk := d', sync := .idle })]
  | .listed h fetch =>
    if fetch then
      [("sync: fetch the page", { s with sync := .fetched h (some (s.server.text h)) })] ++
      (if b.fetchFail > 0 then
        [("network: the fetch fails", { s with sync := .idle, budget := { b with fetchFail := b.fetchFail - 1 } })]
       else [])
    else [("sync: nothing to fetch", { s with sync := .fetched h none })]
  | .fetched h t =>
    if !lockFree then []
    else
      match t with
      | some x =>
        if !d.outbox.isEmpty then [("sync: skip the page (edits pending)", { s with sync := .applied h none })]
        else if fx.versions then
          [("sync: note the version", { s with disk := { d with versions := d.versions ++ [(x, h)] }, sync := .noted h x })]
        else [("sync: write the page", { s with disk := { d with file := some x }, sync := .applied h (some x) })]
      | none => [("sync: apply (nothing)", { s with sync := .applied h none })]
  | .noted h x =>
    [("sync: write the page", { s with disk := { d with file := some x }, sync := .applied h (some x) })]
  | .applied h t =>
    let d' := match t with
      | some x => { d with blob := some x, base := some h }
      | none => d
    [("sync: save the state", { s with disk := { d' with head := some h, resync := false }, sync := .idle })]

/-- What a crash leaves, once the app has started again. -/
def restarted (fx : Fixes) (s : State) : State :=
  let d := s.disk
  let file := if fx.replay then (d.outbox.getLast?.map (·.text)).orElse (fun _ => d.file) else d.file
  { s with disk := { d with file := file }, ed := none, saving := none, sync := .idle,
           budget := { s.budget with crash := s.budget.crash - 1 } }

def faultSteps (fx : Fixes) (s : State) : List (String × State) :=
  let b := s.budget
  (if b.crash > 0 then [("CRASH, then the app starts again", restarted fx s)] else []) ++
  (if b.agent > 0 then
    let srv := s.server
    [("agent: commits an edit",
      { s with server := { srv with hist := srv.hist ++ [union srv.headText [s.nextId]], head := srv.hist.length },
               nextId := s.nextId + 1, budget := { b with agent := b.agent - 1 } })]
   else [])

/-- Every step from `s`, with what it is. -/
def next (fx : Fixes) (s : State) : List (String × State) :=
  editorSteps s ++ savingSteps s ++ syncSteps fx s ++ faultSteps fx s

end Spaces
