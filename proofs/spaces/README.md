# A model of the space copy, checked in Lean

`Spaces/Model.lean` models one page of `crates/osom-hub/src/spaces.rs`: the copy on disk, the open editor, the background sync and the server. Each durable write in the Rust code is one step, and a crash can fall between any two. `Spaces/Check.lean` states what must hold and searches every reachable state, breadth first, so each counterexample is a shortest one.

What must hold:

- **No loss:** an edit that reached the disk stays in the file, the outbox, `rejected/` or the server.
- **Saved means safe:** an edit the editor was told is saved is somewhere durable.
- **Never stuck:** with nothing pending, the copy equals the server, or the next pull will make it so.
- **Right base:** an entry is sent on a commit whose text is the text it started from.

`Fixes` switches on the fixes one at a time, so the output shows which fix removes which counterexample.

## Proved, for any number of steps

`Spaces/Proof.lean` proves, with every fix on, for every state reachable from the start under any budget of edits, crashes, refusals, lost messages and failed fetches or writes:

- `saved_is_kept`: an edit the editor was told is saved is kept, in the outbox, in `rejected/` or on the server.
- `kept_step`: no step drops a kept edit, a crash included. "Kept" counts the outbox as it stands once a save in progress finishes or is undone, so a save that fails takes back only its own, unsaved edits.
- `kept_is_durable`: a kept edit is in the outbox, in `rejected/` or on the server.

The proof is an invariant (`Inv`) shown to hold at the start and to survive every kind of step. It uses only Lean's standard axioms (`#print axioms saved_is_kept`) and no `sorry`. "Never stuck" and "right base" are checked by the search only, within its budgets.

## Run

```sh
export PATH="$HOME/.elan/bin:$PATH"
lake build                                       # checks the proof
./.lake/build/bin/check                          # the search; traces for the code as it is
./.lake/build/bin/check --traces                 # traces for every configuration
```

## What it leaves out

One page, so nothing about several files (deletions in a full listing, outbox numbering). No deletes, no comment files. The page always exists once pulled, so the Rust code's `ABSENT` version isn't modelled, and the model keeps every version where the Rust code keeps the last eight per file. One sync at a time. The server is assumed to keep every commit, answer a repeated `change_id` the same way, and merge without dropping either side. The search is exhaustive only within its budgets (edits, crashes, refusals, lost messages, agent commits, failed fetches and writes), and it checks this model, not the Rust code.
