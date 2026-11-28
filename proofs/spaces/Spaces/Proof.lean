import Spaces.Model

/-!
# Nothing is lost, for any number of steps

With every fix on, in every state reachable from the start (any budget of
edits, crashes, refusals, lost messages, failed fetches and writes):

* each edit the editor was told is saved is kept: in the outbox, in
  `rejected/`, or on the server (`saved_is_kept`);
* a step never drops a kept edit, a crash included (`kept_step`).

"Kept" counts the outbox as it stands once a save in progress is finished or
undone, so a save that fails takes back only its own edits.
-/
namespace Spaces

def all : Fixes := { replay := true, refusalOrder := true, versions := true, refusedBase := true }

@[simp] theorem all_replay : all.replay = true := rfl
@[simp] theorem all_refusalOrder : all.refusalOrder = true := rfl
@[simp] theorem all_versions : all.versions = true := rfl
@[simp] theorem all_refusedBase : all.refusedBase = true := rfl

/-! ## Text -/

def Sub (a b : Text) : Prop := ∀ x, x ∈ a → x ∈ b

theorem mem_ins (x a : Nat) (l : List Nat) : x ∈ ins a l ↔ x = a ∨ x ∈ l := by
  induction l with
  | nil => simp [ins]
  | cons y ys ih =>
    simp only [ins]
    split
    · simp
    · split
      · rename_i h; subst h; simp
      · simp [ih]; grind

theorem mem_union (x : Nat) (a b : Text) : x ∈ union a b ↔ x ∈ a ∨ x ∈ b := by
  unfold union
  induction b generalizing a with
  | nil => simp
  | cons y ys ih => simp [List.foldl, ih, mem_ins]; grind

/-! ## What is kept -/

def lastText (l : List Entry) : Option Text := l.getLast?.map (·.text)

def Sync.entry : Sync → Option Entry
  | .sending e | .answered e _ | .accepted e | .refusing1 e | .refusing2 e => some e
  | _ => none

/-- The outbox once a save in progress is finished or undone. -/
def stableOutbox (s : State) : List Entry :=
  match s.saving with
  | some (.write _ u) => undo s.disk.outbox u
  | _ => s.disk.outbox

def Kept (s : State) (x : Nat) : Prop :=
  (∃ e ∈ stableOutbox s, x ∈ e.text) ∨ (∃ r ∈ s.disk.rejected, x ∈ r.text) ∨ x ∈ s.server.headText

inductive Reachable (fx : Fixes) (b : Budget) : State → Prop
  | init : Reachable fx b (initial b)
  | step {s s' : State} {l : String} : Reachable fx b s → (l, s') ∈ next fx s → Reachable fx b s'

/-! ## Lists -/

theorem dropLast_append_last {α : Type} : ∀ {l : List α} {a : α}, l.getLast? = some a → l.dropLast ++ [a] = l
  | [], _, h => by simp at h
  | [x], a, h => by simp at h; simp [h]
  | x :: y :: rest, a, h => by
    have : (y :: rest).dropLast ++ [a] = y :: rest := dropLast_append_last (by simpa using h)
    simp [List.dropLast, this]

theorem head_dropLast {α : Type} : ∀ {l : List α} {a b : α}, l.getLast? = some a → l.head? = some b → b ≠ a →
    l.dropLast.head? = some b
  | [], _, _, h, _, _ => by simp at h
  | [x], a, b, h, hh, hne => by simp at h hh; subst h hh; exact absurd rfl hne
  | x :: y :: rest, _, _, _, hh, _ => by simpa [List.dropLast] using hh

theorem head_dropLast_append {α : Type} {l : List α} {a b c : α} (hl : l.getLast? = some a)
    (hh : l.head? = some b) (hne : b ≠ a) : (l.dropLast ++ [c]).head? = some b := by
  have := head_dropLast hl hh hne
  cases hd : l.dropLast with
  | nil => simp [hd] at this
  | cons x xs => simp [hd] at this ⊢; exact this

theorem mem_of_mem_dropLast' {α : Type} {x : α} : ∀ {l : List α}, x ∈ l.dropLast → x ∈ l
  | [], h => by simp at h
  | [_], h => by simp at h
  | y :: z :: rest, h => by
    simp [List.dropLast] at h
    rcases h with h | h
    · simp [h]
    · exact List.mem_cons_of_mem _ (mem_of_mem_dropLast' h)

theorem ne_of_sent {a b : Entry} (ha : a.sent = true) (hb : b.sent = false) : a ≠ b := by
  intro h; subst h; simp [ha] at hb

/-- The entry with a given change id, among entries with distinct ids. -/
theorem eq_of_cid {l : List Entry} (hn : (l.map (·.cid)).Nodup) {a b : Entry} (ha : a ∈ l) (hb : b ∈ l)
    (hc : a.cid = b.cid) : a = b := by
  induction l with
  | nil => simp at ha
  | cons y ys ih =>
    simp only [List.map_cons, List.nodup_cons, List.mem_map] at hn
    simp only [List.mem_cons] at ha hb
    rcases ha with rfl | ha <;> rcases hb with rfl | hb
    · rfl
    · exact absurd ⟨b, hb, hc.symm⟩ hn.1
    · exact absurd ⟨a, ha, hc⟩ hn.1
    · exact ih hn.2 ha hb

theorem mem_of_lookup {a b : Nat} : ∀ {l : List (Nat × Nat)}, l.lookup a = some b → (a, b) ∈ l
  | [], h => by simp [List.lookup] at h
  | (k, v) :: rest, h => by
    simp only [List.lookup] at h
    split at h
    · rename_i hk
      simp at h hk; subst h hk; simp
    · exact List.mem_cons_of_mem _ (mem_of_lookup h)

theorem getElem?_append_old {l xs : List Text} {c : Nat} {t : Text} (h : l[c]? = some t) :
    (l ++ xs)[c]? = some t := by
  have hc : c < l.length := by
    rcases (List.getElem?_eq_some_iff.1 h) with ⟨hc, -⟩; exact hc
  rw [List.getElem?_append_left hc, h]

theorem lastText_cons {e : Entry} {rest : List Entry} (h : rest ≠ []) :
    lastText (e :: rest) = lastText rest := by
  simp [lastText, List.getLast?_cons, h]
  cases rest with
  | nil => exact absurd rfl h
  | cons y ys => simp [List.getLast?_cons]

theorem removeCid_head {e : Entry} {rest : List Entry} (hn : ((e :: rest).map (·.cid)).Nodup) :
    removeCid e.cid (e :: rest) = rest := by
  simp only [List.map_cons, List.nodup_cons, List.mem_map] at hn
  simp only [removeCid, List.filter_cons, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
  apply List.filter_eq_self.2
  intro a ha
  simp only [bne_iff_ne, ne_eq]
  intro hc; exact hn.1 ⟨a, ha, hc⟩

/-! ## The invariant -/

/-- What holds in every reachable state (with every fix on). `A` is any set
of edits already kept; the invariant says they stay kept, along with every
saved one. -/
structure Inv (A : Text) (s : State) : Prop where
  /-- Every commit's text is in the head: the server merges by union. -/
  histSub : ∀ (c : Nat) (t : Text), s.server.hist[c]? = some t → Sub t s.server.headText
  edSub : ∀ e : Editor, s.ed = some e → Sub e.opened e.text
  /-- A save in progress has an editor, and its text is in the editor. -/
  editing : s.saving.isSome → s.ed.isSome
  saveSub : ∀ (t : Text) (e : Editor), (s.saving = some (.queue t) ∨ ∃ u, s.saving = some (.write t u)) → s.ed = some e → Sub t e.text
  queued : ∀ t : Text, s.saving = some (.queue t) → ∃ o, s.disk.file = some o ∧ Sub o t
  /-- With no file write pending, the file holds the newest entry. -/
  fileLast : (s.saving = none ∨ ∃ t, s.saving = some (.queue t)) → s.disk.outbox ≠ [] →
    lastText s.disk.outbox = s.disk.file
  writing : ∀ (t : Text) (u : Undo), s.saving = some (.write t u) →
    ∃ last, s.disk.outbox.getLast? = some last ∧ last.text = t ∧ last.sent = false
  writingDrop : ∀ t : Text, s.saving = some (.write t .drop) →
    s.disk.outbox.dropLast ≠ [] → lastText s.disk.outbox.dropLast = s.disk.file
  writingRestore : ∀ (t : Text) (x : Entry), s.saving = some (.write t (.restore x)) →
    x.sent = false ∧ (s.disk.outbox.getLast?.map (·.cid)) = some x.cid ∧ Sub x.text t ∧ s.disk.file = some x.text
  locked : s.sync.locked = true → s.saving = none
  noted : ∀ (h : Nat) (x : Text), s.sync = .noted h x → s.disk.outbox = []
  /-- The entry the sync works on is the first in the outbox, and sent. -/
  held : ∀ e : Entry, s.sync.entry = some e → s.disk.outbox.head? = some e ∧ e.sent = true
  answered : ∀ (e : Entry) (c : Nat), s.sync = .answered e (.ok c) → Sub e.text s.server.headText
  accepted : ∀ e : Entry, s.sync = .accepted e → Sub e.text s.server.headText
  refusing : ∀ e : Entry, s.sync = .refusing2 e → e ∈ s.disk.rejected
  /-- A change id the server has seen belongs to a sent entry, whose text is that commit's. -/
  seen : ∀ (cid c : Nat), (cid, c) ∈ s.server.seen → ∀ e : Entry, (e ∈ s.disk.outbox ∨ s.sync.entry = some e) →
    e.cid = cid → e.sent = true ∧ s.server.hist[c]? = some e.text
  seenLt : ∀ (cid c : Nat), (cid, c) ∈ s.server.seen → cid < s.nextCid
  cidLt : ∀ e ∈ s.disk.outbox, e.cid < s.nextCid
  nodup : (s.disk.outbox.map (·.cid)).Nodup
  saved : ∀ x, x ∈ A ∨ x ∈ s.acked → Kept s x

theorem kept_congr {s s' : State} (ho : stableOutbox s' = stableOutbox s)
    (hr : s'.disk.rejected = s.disk.rejected) (hh : s'.server.headText = s.server.headText) (x : Nat) :
    Kept s' x ↔ Kept s x := by
  simp [Kept, ho, hr, hh]

theorem stable_of_none {s : State} (h : s.saving = none) : stableOutbox s = s.disk.outbox := by
  simp [stableOutbox, h]

theorem stable_of_queue {s : State} {t : Text} (h : s.saving = some (.queue t)) :
    stableOutbox s = s.disk.outbox := by
  simp [stableOutbox, h]

theorem inv_init (b : Budget) : Inv [] (initial b) := by
  constructor <;> simp [initial, Sync.entry, Sync.locked, stableOutbox, Kept, Sub, Server.headText, Server.text]
  intro c t h x hx
  cases c with
  | zero => simp at h; subst h; simpa using hx
  | succ n => simp at h

/-! ## Each kind of step keeps the invariant -/

theorem inv_editor {A : Text} {s s' : State} {l : String} (h : Inv A s) (hs : (l, s') ∈ editorSteps s) : Inv A s' := by
  unfold editorSteps at hs
  cases hed : s.ed with
  | none =>
    have hsv : s.saving = none := by
      cases hv : s.saving with
      | none => rfl
      | some _ => have := h.editing (by simp [hv]); simp [hed] at this
    cases hf : s.disk.file with
    | none => simp [hed, hf] at hs
    | some t =>
      simp [hed, hf] at hs
      obtain ⟨-, rfl⟩ := hs
      exact { h with
        edSub := by intro e he; simp at he; subst he; intro x hx; exact hx
        editing := by simp
        saveSub := by intro t e ht; simp [hsv] at ht }
  | some e =>
    simp only [hed, List.mem_append] at hs
    rcases hs with (hs | hs) | hs
    · -- Type an edit.
      split at hs <;> simp at hs
      obtain ⟨-, rfl⟩ := hs
      exact { h with
        edSub := by
          intro e' he' x hx; simp at he'; subst he'
          exact (mem_union _ _ _).2 (Or.inl (h.edSub e hed x hx))
        editing := by simp
        saveSub := by
          intro t e' ht he' x hx; simp at he'; subst he'
          exact (mem_union _ _ _).2 (Or.inl (h.saveSub t e ht hed x hx)) }
    · -- Close the editor.
      split at hs <;> simp at hs
      rename_i hsv
      obtain ⟨-, rfl⟩ := hs
      have hsv : s.saving = none := by simpa using hsv
      exact { h with
        edSub := by simp
        editing := by simp [hsv]
        saveSub := by intro t e ht; simp [hsv] at ht }
    · -- Save.
      split at hs <;> simp at hs
      rename_i hc
      obtain ⟨-, rfl⟩ := hs
      simp only [Bool.and_eq_true, Option.isNone_iff_eq_none, Bool.not_eq_true', bne_iff_ne, ne_eq,
        beq_iff_eq] at hc
      obtain ⟨⟨⟨hsv, hlk⟩, -⟩, hfile⟩ := hc
      exact { h with
        edSub := by intro e' he'; simp at he'; subst he'; exact h.edSub e hed
        editing := by simp
        saveSub := by
          intro t e' ht he'; simp at ht he'; subst he' ht; intro x hx; exact hx
        queued := by
          intro t ht; simp at ht; subst ht
          exact ⟨e.opened, by simp [saveDisk, hfile], h.edSub e hed⟩
        fileLast := by intro _ hne; simpa [saveDisk] using h.fileLast (Or.inl hsv) hne
        writing := by intro t u ht; simp at ht
        writingDrop := by intro t ht; simp at ht
        writingRestore := by intro t x ht; simp at ht
        locked := by intro hl; simp [hlk] at hl
        noted := by intro hh x hn; simpa [saveDisk] using h.noted hh x hn
        held := by intro e' he'; simpa [saveDisk] using h.held e' he'
        refusing := by intro e' he'; simpa [saveDisk] using h.refusing e' he'
        seen := by intro cid c hc e' he'; simpa [saveDisk] using h.seen cid c hc e' (by simpa [saveDisk] using he')
        cidLt := by intro e' he'; simpa [saveDisk] using h.cidLt e' (by simpa [saveDisk] using he')
        nodup := by simpa [saveDisk] using h.nodup
        saved := by
          intro x hx
          have := h.saved x hx
          simpa [Kept, stableOutbox, saveDisk, hsv] using this }

/-- While a file write is pending, what an undo would leave is in the outbox. -/
theorem undo_in_outbox {A : Text} {s : State} (h : Inv A s) {t : Text} {u : Undo} (hw : s.saving = some (.write t u))
    {e : Entry} (he : e ∈ undo s.disk.outbox u) {x : Nat} (hx : x ∈ e.text) : ∃ e' ∈ s.disk.outbox, x ∈ e'.text := by
  obtain ⟨last, hl, hlt, -⟩ := h.writing t u hw
  cases u with
  | drop => exact ⟨e, mem_of_mem_dropLast' he, hx⟩
  | restore x0 =>
    simp only [undo, List.mem_append, List.mem_singleton] at he
    rcases he with he | rfl
    · exact ⟨e, mem_of_mem_dropLast' he, hx⟩
    · obtain ⟨-, -, hsub, -⟩ := h.writingRestore t e hw
      exact ⟨last, List.mem_of_getLast? hl, hlt ▸ hsub x hx⟩

theorem inv_saving {A : Text} {s s' : State} {l : String} (h : Inv A s) (hs : (l, s') ∈ savingSteps s) : Inv A s' := by
  unfold savingSteps at hs
  cases hv : s.saving with
  | none => simp [hv] at hs
  | some sv =>
    have hed : s.ed.isSome := h.editing (by simp [hv])
    have hnl : s.sync.locked = false := by
      cases hk : s.sync.locked
      · rfl
      · have := h.locked hk; simp [hv] at this
    cases sv with
    | queue t =>
      simp only [hv, List.mem_singleton] at hs
      obtain ⟨o, hfo, hot⟩ := h.queued t hv
      have hfl := h.fileLast (Or.inr ⟨t, hv⟩)
      have hst : stableOutbox s = s.disk.outbox := stable_of_queue hv
      unfold queueStep at hs
      -- A new entry.
      have added : ∀ (hs : (l, s') = ("save: new outbox entry",
          { s with
            disk := { s.disk with outbox := s.disk.outbox ++
              [{ cid := s.nextCid, text := t, sent := false, base := none, frm := s.disk.file.getD [] }] }
            nextCid := s.nextCid + 1
            saving := some (.write t .drop) })), Inv A s' := by
        intro hs
        simp only [Prod.mk.injEq] at hs
        obtain ⟨-, rfl⟩ := hs
        exact { h with
          editing := by simpa using hed
          saveSub := by
            intro t' e ht he; simp at ht he
            exact ht ▸ h.saveSub t e (Or.inl hv) he
          queued := by intro t' ht; simp at ht
          fileLast := by intro hq; simp at hq
          writing := by intro t' u ht; simp at ht; obtain ⟨rfl, -⟩ := ht; simp
          writingDrop := by
            intro t' _ hne
            simp at hne ⊢
            simpa [lastText] using hfl hne
          writingRestore := by intro t' x ht; simp at ht
          locked := by intro hl; simp [hnl] at hl
          noted := by intro hh x hn; rw [hn] at hnl; simp [Sync.locked] at hnl
          held := by
            intro e he
            obtain ⟨hh, hsent⟩ := h.held e he
            refine ⟨?_, hsent⟩
            cases ho : s.disk.outbox with
            | nil => simp [ho] at hh
            | cons y ys => simp [ho] at hh ⊢; exact hh
          seen := by
            intro cid c hc e he hcid
            simp only [List.mem_append, List.mem_singleton] at he
            rcases he with (he | rfl) | he
            · exact h.seen cid c hc e (Or.inl he) hcid
            · have := h.seenLt cid c hc; simp at hcid; omega
            · exact h.seen cid c hc e (Or.inr he) hcid
          seenLt := by intro cid c hc; have := h.seenLt cid c hc; simp; omega
          cidLt := by
            intro e he
            simp only [List.mem_append, List.mem_singleton] at he
            rcases he with he | rfl
            · have := h.cidLt e he; simp; omega
            · simp
          nodup := by
            simp only [List.map_append, List.map_cons, List.map_nil]
            refine List.nodup_append.2 ⟨h.nodup, by simp, ?_⟩
            intro a ha b hb
            simp at hb; subst hb
            obtain ⟨e, he, rfl⟩ := List.mem_map.1 ha
            have := h.cidLt e he; omega
          saved := by
            intro x hx
            have := h.saved x hx
            rw [Kept, hst] at this
            simpa [Kept, stableOutbox, undo] using this }
      cases hlast : s.disk.outbox.getLast? with
      | none => simp only [hlast] at hs; exact added hs
      | some last =>
        simp only [hlast] at hs
        split at hs
        · exact added hs
        · -- Fold into the unsent newest entry.
          rename_i hunsent
          simp only [Bool.not_eq_true] at hunsent
          simp only [Prod.mk.injEq] at hs
          obtain ⟨-, rfl⟩ := hs
          have hne : s.disk.outbox ≠ [] := by intro h0; simp [h0] at hlast
          have hlo : last.text = o := by
            have := hfl hne; simp [lastText, hlast, hfo] at this; exact this
          have hmem : last ∈ s.disk.outbox := List.mem_of_getLast? hlast
          exact { h with
            editing := by simpa using hed
            saveSub := by
              intro t' e ht he; simp at ht he
              exact ht ▸ h.saveSub t e (Or.inl hv) he
            queued := by intro t' ht; simp at ht
            fileLast := by intro hq; simp at hq
            writing := by intro t' u ht; simp at ht; obtain ⟨rfl, -⟩ := ht; simp [hunsent]
            writingDrop := by intro t' ht; simp at ht
            writingRestore := by
              intro t' x ht; simp at ht; obtain ⟨rfl, rfl⟩ := ht
              exact ⟨hunsent, by simp, hlo ▸ hot, by simp [hfo, hlo]⟩
            locked := by intro hl; simp [hnl] at hl
            noted := by intro hh x hn; rw [hn] at hnl; simp [Sync.locked] at hnl
            held := by
              intro e he
              obtain ⟨hh, hsent⟩ := h.held e he
              exact ⟨head_dropLast_append hlast hh (ne_of_sent hsent hunsent), hsent⟩
            seen := by
              intro cid c hc e he hcid
              simp only [List.mem_append, List.mem_singleton] at he
              rcases he with (he | rfl) | he
              · exact h.seen cid c hc e (Or.inl (mem_of_mem_dropLast' he)) hcid
              · have := (h.seen cid c hc last (Or.inl hmem) (by simpa using hcid)).1
                simp [hunsent] at this
              · exact h.seen cid c hc e (Or.inr he) hcid
            cidLt := by
              intro e he
              simp only [List.mem_append, List.mem_singleton] at he
              rcases he with he | rfl
              · exact h.cidLt e (mem_of_mem_dropLast' he)
              · exact h.cidLt last hmem
            nodup := by
              have := h.nodup
              rw [← dropLast_append_last hlast] at this
              simpa using this
            saved := by
              intro x hx
              have := h.saved x hx
              rw [Kept, hst] at this
              simp only [Kept, stableOutbox, undo]
              simpa [dropLast_append_last hlast] using this }
    | write t u =>
      simp only [hv, List.mem_cons, List.mem_append] at hs
      obtain ⟨last, hlast, hlt, hls⟩ := h.writing t u hv
      have hmem : last ∈ s.disk.outbox := List.mem_of_getLast? hlast
      rcases hs with hs | hs
      · -- The file is written: Saved.
        simp only [Prod.mk.injEq] at hs
        obtain ⟨-, rfl⟩ := hs
        exact { h with
          edSub := by
            intro e he
            cases hse : s.ed with
            | none => simp [hse] at he
            | some e0 =>
              simp [hse] at he; subst he
              exact h.saveSub t e0 (Or.inr ⟨u, hv⟩) hse
          editing := by simp
          saveSub := by intro t' e ht; simp at ht
          queued := by intro t' ht; simp at ht
          fileLast := by
            intro _ hne
            simp [lastText, hlast, hlt]
          writing := by intro t' u' ht; simp at ht
          writingDrop := by intro t' ht; simp at ht
          writingRestore := by intro t' x ht; simp at ht
          locked := by intro _; rfl
          saved := by
            intro x hx
            simp only [Kept, stableOutbox]
            have hx' : (x ∈ A ∨ x ∈ s.acked) ∨ x ∈ t := by
              rcases hx with hx | hx
              · exact Or.inl (Or.inl hx)
              · rcases (mem_union _ _ _).1 hx with hx | hx
                · exact Or.inl (Or.inr hx)
                · exact Or.inr hx
            rcases hx' with hx | hx
            · rcases h.saved x hx with ⟨e, he, hxe⟩ | hr | hh
              · simp only [stableOutbox, hv] at he
                exact Or.inl (undo_in_outbox h hv he hxe)
              · exact Or.inr (Or.inl hr)
              · exact Or.inr (Or.inr hh)
            · exact Or.inl ⟨last, hmem, hlt ▸ hx⟩ }
      · -- The file write fails: the entry is undone.
        split at hs <;> simp at hs
        obtain ⟨-, rfl⟩ := hs
        exact { h with
          editing := by simp
          saveSub := by intro t' e ht; simp at ht
          queued := by intro t' ht; simp at ht
          fileLast := by
            intro _ hne
            cases u with
            | drop => exact h.writingDrop t hv (by simpa [undo] using hne)
            | restore x0 =>
              obtain ⟨-, -, -, hf⟩ := h.writingRestore t x0 hv
              simp [undo, lastText, hf]
          writing := by intro t' u' ht; simp at ht
          writingDrop := by intro t' ht; simp at ht
          writingRestore := by intro t' x ht; simp at ht
          locked := by intro _; rfl
          noted := by intro hh x hn; rw [hn] at hnl; simp [Sync.locked] at hnl
          held := by
            intro e he
            obtain ⟨hh, hsent⟩ := h.held e he
            refine ⟨?_, hsent⟩
            cases u with
            | drop => exact head_dropLast hlast hh (ne_of_sent hsent hls)
            | restore x0 => exact head_dropLast_append hlast hh (ne_of_sent hsent hls)
          seen := by
            intro cid c hc e he hcid
            cases u with
            | drop =>
              simp only [undo] at he
              exact h.seen cid c hc e (he.imp_left mem_of_mem_dropLast') hcid
            | restore x0 =>
              simp only [undo, List.mem_append, List.mem_singleton] at he
              rcases he with (he | rfl) | he
              · exact h.seen cid c hc e (Or.inl (mem_of_mem_dropLast' he)) hcid
              · obtain ⟨hxs, hxc, -, -⟩ := h.writingRestore t e hv
                simp [hlast] at hxc
                have := (h.seen cid c hc last (Or.inl hmem) (by simpa [← hxc] using hcid)).1
                simp [hls] at this
              · exact h.seen cid c hc e (Or.inr he) hcid
          cidLt := by
            intro e he
            cases u with
            | drop => exact h.cidLt e (mem_of_mem_dropLast' he)
            | restore x0 =>
              simp only [undo, List.mem_append, List.mem_singleton] at he
              rcases he with he | rfl
              · exact h.cidLt e (mem_of_mem_dropLast' he)
              · obtain ⟨-, hxc, -, -⟩ := h.writingRestore t e hv
                simp [hlast] at hxc
                exact hxc ▸ h.cidLt last hmem
          nodup := by
            cases u with
            | drop => exact (List.dropLast_sublist _).map _ |>.nodup h.nodup
            | restore x0 =>
              obtain ⟨-, hxc, -, -⟩ := h.writingRestore t x0 hv
              simp [hlast] at hxc
              have := h.nodup
              rw [← dropLast_append_last hlast] at this
              simpa [undo, hxc] using this
          saved := by
            intro x hx
            have := h.saved x hx
            simpa [Kept, stableOutbox, hv] using this }

theorem refused_disk (d : Disk) (e : Entry) :
    (refused all d e).outbox = d.outbox ∧ (refused all d e).file = d.file ∧ (refused all d e).rejected = d.rejected := by
  unfold refused; cases e.base <;> simp [all]

theorem inv_sync {A : Text} {s s' : State} {l : String} (h : Inv A s) (hs : (l, s') ∈ syncSteps all s) : Inv A s' := by
  cases hsy : s.sync with
  | idle =>
    simp only [syncSteps, hsy] at hs
    cases ho : s.disk.outbox with
    | cons e rest =>
      simp only [ho] at hs
      split at hs
      · simp at hs
      rename_i hfree
      simp only [Sync.locked, Bool.not_false, Bool.and_true, Bool.not_eq_true, Option.isNone_iff_eq_none] at hfree
      have hsv : s.saving = none := by simpa using hfree
      split at hs
      · -- Send the (already sent) first entry again.
        rename_i hsent
        simp at hs; obtain ⟨-, rfl⟩ := hs
        exact { h with
          locked := by intro hl; simp [Sync.locked] at hl
          noted := by intro hh x hn; simp at hn
          held := by intro e' he'; simp [Sync.entry] at he'; subst he'; simp [ho, hsent]
          answered := by intro e' c hc; simp at hc
          accepted := by intro e' hc; simp at hc
          refusing := by intro e' hc; simp at hc
          seen := by
            intro cid c hc e' he' hcid
            simp [Sync.entry] at he'
            rcases he' with he' | he'
            · exact h.seen cid c hc e' (Or.inl he') hcid
            · subst he'; exact h.seen cid c hc _ (Or.inl (by simp [ho])) hcid }
      · -- Freeze and send the first entry.
        rename_i hunsent
        simp only [Bool.not_eq_true] at hunsent
        simp at hs; obtain ⟨-, rfl⟩ := hs
        have hnot : ∀ c, (e.cid, c) ∉ s.server.seen := by
          intro c hc
          have := (h.seen e.cid c hc e (Or.inl (by simp [ho])) rfl).1
          simp [hunsent] at this
        exact { h with
          fileLast := by
            intro _ _
            have := h.fileLast (Or.inl hsv) (by simp [ho])
            rw [ho] at this
            cases rest with
            | nil => simpa [lastText] using this
            | cons y ys => rw [lastText_cons (by simp)] at this ⊢; exact this
          writing := by intro t u ht; simp [hsv] at ht
          writingDrop := by intro t ht; simp [hsv] at ht
          writingRestore := by intro t x ht; simp [hsv] at ht
          locked := by intro hl; simp [Sync.locked] at hl
          noted := by intro hh x hn; simp at hn
          held := by intro e' he'; simp [Sync.entry] at he'; subst he'; simp
          answered := by intro e' c hc; simp at hc
          accepted := by intro e' hc; simp at hc
          refusing := by intro e' hc; simp at hc
          seen := by
            intro cid c hc e' he' hcid
            simp [Sync.entry] at he'
            rcases he' with (rfl | he') | rfl
            · exact absurd (by simpa using hcid ▸ hc) (hnot c)
            · exact h.seen cid c hc e' (Or.inl (by simp [ho, he'])) hcid
            · exact absurd (by simpa using hcid ▸ hc) (hnot c)
          cidLt := by
            intro e' he'
            simp at he'
            rcases he' with rfl | he'
            · exact h.cidLt e (by simp [ho])
            · exact h.cidLt e' (by simp [ho, he'])
          nodup := by simpa [ho] using h.nodup
          saved := by
            intro x hx
            rcases h.saved x hx with ⟨e', he', hxe⟩ | hr | hh
            · simp only [stableOutbox, hsv, ho, List.mem_cons] at he'
              left
              simp only [stableOutbox, hsv, List.mem_cons]
              rcases he' with rfl | he'
              · exact ⟨_, Or.inl rfl, hxe⟩
              · exact ⟨e', Or.inr he', hxe⟩
            · exact Or.inr (Or.inl hr)
            · exact Or.inr (Or.inr hh) }
    | nil =>
      simp only [ho] at hs
      simp at hs; obtain ⟨-, rfl⟩ := hs
      exact { h with
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          simp [Sync.entry] at he'
          exact h.seen cid c hc e' (Or.inl he') hcid }
  | sending e =>
    simp only [syncSteps, hsy, receive] at hs
    rw [List.mem_append] at hs
    obtain ⟨hhead, hsent⟩ := h.held e (by simp [Sync.entry, hsy])
    have hmem : e ∈ s.disk.outbox := by
      cases ho : s.disk.outbox with
      | nil => simp [ho] at hhead
      | cons y ys => simp [ho] at hhead; simp [hhead]
    -- What holds whenever the sync now waits on an answer about `e`.
    have wait : ∀ (r : Reply) (srv : Server) (b : Budget),
        (∀ (c : Nat) (t : Text), s.server.hist[c]? = some t → srv.hist[c]? = some t) →
        Sub s.server.headText srv.headText →
        (∀ (c : Nat) (t : Text), srv.hist[c]? = some t → Sub t srv.headText) →
        (∀ (cid c : Nat), (cid, c) ∈ srv.seen →
          (cid, c) ∈ s.server.seen ∨ (cid = e.cid ∧ srv.hist[c]? = some e.text)) →
        (∀ c : Nat, r = .ok c → Sub e.text srv.headText) →
        Inv A { s with server := srv, sync := .answered e r, budget := b } := by
      intro r srv b hold hgrow hsub hseen hok
      exact { h with
        histSub := hsub
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'; subst he'; exact ⟨hhead, hsent⟩
        answered := by intro e' c hc; simp at hc; obtain ⟨rfl, rfl⟩ := hc; exact hok c rfl
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          have he'' : e' ∈ s.disk.outbox ∨ s.sync.entry = some e' := by
            simp [Sync.entry] at he'; rcases he' with he' | rfl
            · exact Or.inl he'
            · exact Or.inr (by simp [Sync.entry, hsy])
          rcases hseen cid c hc with hold' | ⟨rfl, hc'⟩
          · obtain ⟨h1, h2⟩ := h.seen cid c hold' e' he'' hcid
            exact ⟨h1, hold c _ h2⟩
          · have he'e : e' = e := by
              rcases he'' with he' | he'
              · exact eq_of_cid h.nodup he' hmem hcid
              · simp [Sync.entry, hsy] at he'; exact he'.symm
            subst he'e; exact ⟨hsent, hc'⟩
        seenLt := by
          intro cid c hc
          rcases hseen cid c hc with hold' | ⟨rfl, -⟩
          · exact h.seenLt cid c hold'
          · exact h.cidLt e hmem
        saved := by
          intro x hx
          rcases h.saved x hx with he' | hr | hh
          · exact Or.inl he'
          · exact Or.inr (Or.inl hr)
          · exact Or.inr (Or.inr (hgrow x hh)) }
    have same := fun (r : Reply) (b : Budget) (hok : ∀ c, r = .ok c → Sub e.text s.server.headText) =>
      wait r s.server b (fun _ _ h => h) (fun _ h => h) h.histSub (fun cid c h => Or.inl h) hok
    -- The server accepts: two commits, the entry's and the merge.
    let c := s.server.hist.length
    let srv' : Server := { hist := s.server.hist ++ [e.text, union s.server.headText e.text], head := c + 1,
                           seen := (e.cid, c) :: s.server.seen }
    have hhead' : srv'.headText = union s.server.headText e.text := by
      simp [srv', c, Server.headText, Server.text]
    have hgrow' : Sub s.server.headText srv'.headText := by
      rw [hhead']; intro x hx; exact (mem_union _ _ _).2 (Or.inl hx)
    have hold' : ∀ (c : Nat) (t : Text), s.server.hist[c]? = some t → srv'.hist[c]? = some t := by
      intro c t ht; exact getElem?_append_old ht
    have hsub' : ∀ (c' : Nat) (t : Text), srv'.hist[c']? = some t → Sub t srv'.headText := by
      intro c' t ht
      simp only [srv', List.getElem?_append] at ht
      split at ht
      · rename_i hlt
        exact fun x hx => hgrow' x (h.histSub c' t (by simpa [List.getElem?_eq_getElem hlt] using ht) x hx)
      · rw [hhead']
        rename_i hge
        have hk2 : c' - s.server.hist.length < 2 := by
          have := (List.getElem?_eq_some_iff.1 ht).1; simpa using this
        have hk : c' - s.server.hist.length = 0 ∨ c' - s.server.hist.length = 1 := by omega
        rcases hk with hk | hk
        · simp [hk] at ht; subst ht; intro x hx; exact (mem_union _ _ _).2 (Or.inr hx)
        · simp [hk] at ht; subst ht; intro x hx; exact hx
    have hseen' : ∀ (cid c' : Nat), (cid, c') ∈ srv'.seen →
        (cid, c') ∈ s.server.seen ∨ (cid = e.cid ∧ srv'.hist[c']? = some e.text) := by
      intro cid c' hc
      simp [srv'] at hc
      rcases hc with ⟨rfl, rfl⟩ | hc
      · right; simp [srv', c]
      · left; exact hc
    rcases hs with hs | hs
    · -- The request is lost.
      by_cases hb : s.budget.lose > 0 <;> simp [hb] at hs
      obtain ⟨-, rfl⟩ := hs
      exact same .lost _ (by simp)
    · cases hl : s.server.seen.lookup e.cid with
      | some c0 =>
        -- The server already has this change id.
        simp [hl] at hs; obtain ⟨-, rfl⟩ := hs
        have hc := mem_of_lookup hl
        have := (h.seen e.cid c0 hc e (Or.inr (by simp [Sync.entry, hsy])) rfl).2
        exact same (.ok c0) _ (by intro c' hc'; cases hc'; exact h.histSub c0 e.text this)
      | none =>
        simp only [hl, List.mem_append, List.mem_singleton] at hs
        rcases hs with (hs | hs) | hs
        · by_cases hb : s.budget.refuse > 0 <;> simp [hb] at hs
          obtain ⟨-, rfl⟩ := hs
          exact same .refused _ (by simp)
        · simp at hs; obtain ⟨-, rfl⟩ := hs
          exact wait (.ok c) srv' _ hold' hgrow' hsub' hseen'
            (by intro c' _; rw [hhead']; intro x hx; exact (mem_union _ _ _).2 (Or.inr hx))
        · by_cases hb : s.budget.lose > 0 <;> simp [hb] at hs
          obtain ⟨-, rfl⟩ := hs
          exact wait .lost srv' _ hold' hgrow' hsub' hseen' (by simp)
  | answered e r =>
    have hheld := h.held e (by simp [Sync.entry, hsy])
    cases r with
    | lost =>
      simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
      exact { h with
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          simp [Sync.entry] at he'
          exact h.seen cid c hc e' (Or.inl he') hcid }
    | ok c =>
      simp only [syncSteps, hsy] at hs
      split at hs
      · simp at hs
      rename_i hfree
      have hsv : s.saving = none := by simpa [Sync.locked] using hfree
      simp at hs; obtain ⟨-, rfl⟩ := hs
      exact { h with
        locked := by intro _; exact hsv
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'; subst he'; exact hheld
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc; subst hc; exact h.answered e c hsy
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c' hc e' he' hcid
          simp [Sync.entry] at he'
          rcases he' with he' | he'
          · exact h.seen cid c' hc e' (Or.inl he') hcid
          · subst he'; exact h.seen cid c' hc _ (Or.inr (by simp [Sync.entry, hsy])) hcid }
    | refused =>
      simp only [syncSteps, hsy] at hs
      split at hs
      · simp at hs
      rename_i hfree
      have hsv : s.saving = none := by simpa [Sync.locked] using hfree
      simp at hs; obtain ⟨-, rfl⟩ := hs
      obtain ⟨hro, hrf, hrr⟩ := refused_disk s.disk e
      exact { h with
        fileLast := by intro hq hne; simp [hro, hrf] at hne ⊢; exact h.fileLast hq hne
        queued := by intro t ht; simp [hsv] at ht
        writing := by intro t u ht; simp [hsv] at ht
        writingDrop := by intro t ht; simp [hsv] at ht
        writingRestore := by intro t x ht; simp [hsv] at ht
        locked := by intro _; exact hsv
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'; subst he'; simpa [hro] using hheld
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c' hc e' he' hcid
          simp [Sync.entry, hro] at he'
          rcases he' with he' | he'
          · exact h.seen cid c' hc e' (Or.inl he') hcid
          · subst he'; exact h.seen cid c' hc _ (Or.inr (by simp [Sync.entry, hsy])) hcid
        cidLt := by intro e' he'; simp [hro] at he'; exact h.cidLt e' he'
        nodup := by simpa [hro] using h.nodup
        saved := by
          intro x hx
          have := h.saved x hx
          simpa [Kept, stableOutbox, hsv, hro, hrr] using this }
  | accepted e =>
    have hsv : s.saving = none := h.locked (by simp [hsy, Sync.locked])
    obtain ⟨hhead, -⟩ := h.held e (by simp [Sync.entry, hsy])
    simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
    cases ho : s.disk.outbox with
    | nil => simp [ho] at hhead
    | cons y rest =>
      simp [ho] at hhead; subst hhead
      have hn := h.nodup; rw [ho] at hn
      have hrm := removeCid_head hn
      exact { h with
        queued := by intro t ht; simp [hsv] at ht
        writing := by intro t u ht; simp [hsv] at ht
        writingDrop := by intro t ht; simp [hsv] at ht
        writingRestore := by intro t x ht; simp [hsv] at ht
        fileLast := by
          intro hq hne
          simp only [ho, hrm] at hne ⊢
          have := h.fileLast hq (by simp [ho]); rw [ho, lastText_cons hne] at this; exact this
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          simp [Sync.entry, ho, hrm] at he'
          exact h.seen cid c hc e' (Or.inl (by simp [ho, he'])) hcid
        cidLt := by intro e' he'; simp [ho, hrm] at he'; exact h.cidLt e' (by simp [ho, he'])
        nodup := by simp only [ho, hrm]; simp at hn; exact hn.2
        saved := by
          intro x hx
          rcases h.saved x hx with ⟨e', he', hxe⟩ | hr | hh
          · simp only [stableOutbox, hsv, ho, List.mem_cons] at he'
            rcases he' with rfl | he'
            · exact Or.inr (Or.inr (h.accepted e' hsy x hxe))
            · left; simp only [stableOutbox, hsv, ho, hrm]; exact ⟨e', he', hxe⟩
          · exact Or.inr (Or.inl hr)
          · exact Or.inr (Or.inr hh) }
  | refusing1 e =>
    have hsv : s.saving = none := h.locked (by simp [hsy, Sync.locked])
    have hheld := h.held e (by simp [Sync.entry, hsy])
    simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
    exact { h with
      locked := by intro _; exact hsv
      noted := by intro hh x hn; simp at hn
      held := by intro e' he'; simp [Sync.entry] at he'; subst he'; exact hheld
      answered := by intro e' c hc; simp at hc
      accepted := by intro e' hc; simp at hc
      refusing := by intro e' hc; simp at hc; subst hc; simp
      seen := by
        intro cid c' hc e' he' hcid
        simp [Sync.entry] at he'
        rcases he' with he' | he'
        · exact h.seen cid c' hc e' (Or.inl he') hcid
        · subst he'; exact h.seen cid c' hc _ (Or.inr (by simp [Sync.entry, hsy])) hcid
      saved := by
        intro x hx
        rcases h.saved x hx with he' | ⟨r, hr, hxr⟩ | hh
        · exact Or.inl he'
        · exact Or.inr (Or.inl ⟨r, by simp [hr], hxr⟩)
        · exact Or.inr (Or.inr hh) }
  | refusing2 e =>
    have hsv : s.saving = none := h.locked (by simp [hsy, Sync.locked])
    obtain ⟨hhead, -⟩ := h.held e (by simp [Sync.entry, hsy])
    have hrej := h.refusing e hsy
    simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
    cases ho : s.disk.outbox with
    | nil => simp [ho] at hhead
    | cons y rest =>
      simp [ho] at hhead; subst hhead
      have hn := h.nodup; rw [ho] at hn
      have hrm := removeCid_head hn
      exact { h with
        queued := by intro t ht; simp [hsv] at ht
        writing := by intro t u ht; simp [hsv] at ht
        writingDrop := by intro t ht; simp [hsv] at ht
        writingRestore := by intro t x ht; simp [hsv] at ht
        fileLast := by
          intro hq hne
          simp only [ho, hrm] at hne ⊢
          have := h.fileLast hq (by simp [ho]); rw [ho, lastText_cons hne] at this; exact this
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          simp [Sync.entry, ho, hrm] at he'
          exact h.seen cid c hc e' (Or.inl (by simp [ho, he'])) hcid
        cidLt := by intro e' he'; simp [ho, hrm] at he'; exact h.cidLt e' (by simp [ho, he'])
        nodup := by simp only [ho, hrm]; simp at hn; exact hn.2
        saved := by
          intro x hx
          rcases h.saved x hx with ⟨e', he', hxe⟩ | hr | hh
          · simp only [stableOutbox, hsv, ho, List.mem_cons] at he'
            rcases he' with rfl | he'
            · exact Or.inr (Or.inl ⟨e', hrej, hxe⟩)
            · left; simp only [stableOutbox, hsv, ho, hrm]; exact ⟨e', he', hxe⟩
          · exact Or.inr (Or.inl hr)
          · exact Or.inr (Or.inr hh) }
  | listed hd fetch =>
    simp only [syncSteps, hsy] at hs
    -- Every step from here only moves the sync along, to a state that holds no entry.
    have move : ∀ (sy : Sync) (b : Budget), sy.entry = none → sy.locked = false → (∀ hh x, sy ≠ .noted hh x) →
        (∀ e c, sy ≠ .answered e (.ok c)) → (∀ e, sy ≠ .accepted e) → (∀ e, sy ≠ .refusing2 e) →
        Inv A { s with sync := sy, budget := b } := by
      intro sy b hen hlk hno han hac hre
      exact { h with
        locked := by intro hl; simp [hlk] at hl
        noted := by intro hh x hn; exact absurd hn (hno hh x)
        held := by intro e' he'; simp [hen] at he'
        answered := by intro e' c hc; exact absurd hc (han e' c)
        accepted := by intro e' hc; exact absurd hc (hac e')
        refusing := by intro e' hc; exact absurd hc (hre e')
        seen := by
          intro cid c hc e' he' hcid
          simp [hen] at he'
          exact h.seen cid c hc e' (Or.inl he') hcid }
    split at hs
    · simp only [List.mem_append, List.mem_singleton] at hs
      rcases hs with hs | hs
      · simp at hs; obtain ⟨-, rfl⟩ := hs
        exact move _ _ (by simp [Sync.entry]) (by simp [Sync.locked]) (by simp) (by simp) (by simp) (by simp)
      · split at hs <;> simp at hs
        obtain ⟨-, rfl⟩ := hs
        exact move _ _ (by simp [Sync.entry]) (by simp [Sync.locked]) (by simp) (by simp) (by simp) (by simp)
    · simp at hs; obtain ⟨-, rfl⟩ := hs
      exact move _ _ (by simp [Sync.entry]) (by simp [Sync.locked]) (by simp) (by simp) (by simp) (by simp)
  | fetched hd t =>
    simp only [syncSteps, hsy] at hs
    split at hs
    · simp at hs
    rename_i hfree
    have hsv : s.saving = none := by simpa [Sync.locked] using hfree
    have lockedTo : ∀ (sy : Sync) (d : Disk), sy.entry = none → (∀ hh x, sy = .noted hh x → d.outbox = []) →
        (∀ e c, sy ≠ .answered e (.ok c)) → (∀ e, sy ≠ .accepted e) → (∀ e, sy ≠ .refusing2 e) →
        d.outbox = s.disk.outbox → d.file = s.disk.file → d.rejected = s.disk.rejected →
        Inv A { s with disk := d, sync := sy } := by
      intro sy d hen hno han hac hre hdo hdf hdr
      exact { h with
        queued := by intro t ht; simp [hsv] at ht
        fileLast := by intro hq hne; simp [hdo, hdf] at hne ⊢; exact h.fileLast hq hne
        writing := by intro t u ht; simp [hsv] at ht
        writingDrop := by intro t ht; simp [hsv] at ht
        writingRestore := by intro t x ht; simp [hsv] at ht
        locked := by intro _; exact hsv
        noted := hno
        held := by intro e' he'; simp [hen] at he'
        answered := by intro e' c hc; exact absurd hc (han e' c)
        accepted := by intro e' hc; exact absurd hc (hac e')
        refusing := by intro e' hc; exact absurd hc (hre e')
        seen := by
          intro cid c hc e' he' hcid
          simp [hen, hdo] at he'
          exact h.seen cid c hc e' (Or.inl he') hcid
        cidLt := by intro e' he'; rw [hdo] at he'; exact h.cidLt e' he'
        nodup := by rw [hdo]; exact h.nodup
        saved := by
          intro x hx
          have := h.saved x hx
          simpa [Kept, stableOutbox, hsv, hdo, hdr] using this }
    cases t with
    | none =>
      simp at hs; obtain ⟨-, rfl⟩ := hs
      exact lockedTo _ _ (by simp [Sync.entry]) (by simp) (by simp) (by simp) (by simp) rfl rfl rfl
    | some x =>
      simp only at hs
      split at hs
      · simp at hs; obtain ⟨-, rfl⟩ := hs
        exact lockedTo _ _ (by simp [Sync.entry]) (by simp) (by simp) (by simp) (by simp) rfl rfl rfl
      · rename_i hempty
        simp at hs; obtain ⟨-, rfl⟩ := hs
        exact lockedTo _ _ (by simp [Sync.entry])
          (by intro hh x' hn; simpa using hempty) (by simp) (by simp) (by simp) rfl rfl rfl
  | noted hd x =>
    have hsv : s.saving = none := h.locked (by simp [hsy, Sync.locked])
    have hemp := h.noted hd x hsy
    simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
    exact { h with
      queued := by intro t ht; simp [hsv] at ht
      fileLast := by intro _ hne; simp [hemp] at hne
      writing := by intro t u ht; simp [hsv] at ht
      writingDrop := by intro t ht; simp [hsv] at ht
      writingRestore := by intro t x ht; simp [hsv] at ht
      locked := by intro _; exact hsv
      noted := by intro hh x hn; simp at hn
      held := by intro e' he'; simp [Sync.entry] at he'
      answered := by intro e' c hc; simp at hc
      accepted := by intro e' hc; simp at hc
      refusing := by intro e' hc; simp at hc
      seen := by
        intro cid c hc e' he' hcid
        simp [Sync.entry] at he'
        exact h.seen cid c hc e' (Or.inl he') hcid }
  | applied hd t =>
    have hsv : s.saving = none := h.locked (by simp [hsy, Sync.locked])
    simp [syncSteps, hsy] at hs; obtain ⟨-, rfl⟩ := hs
    have base : ∀ d : Disk, d.outbox = s.disk.outbox → d.file = s.disk.file → d.rejected = s.disk.rejected →
        Inv A { s with disk := { d with head := some hd, resync := false }, sync := .idle } := by
      intro d hdo hdf hdr
      exact { h with
        queued := by intro t ht; simp [hsv] at ht
        fileLast := by intro hq hne; simp [hdo, hdf] at hne ⊢; exact h.fileLast hq hne
        writing := by intro t u ht; simp [hsv] at ht
        writingDrop := by intro t ht; simp [hsv] at ht
        writingRestore := by intro t x ht; simp [hsv] at ht
        locked := by intro hl; simp [Sync.locked] at hl
        noted := by intro hh x hn; simp at hn
        held := by intro e' he'; simp [Sync.entry] at he'
        answered := by intro e' c hc; simp at hc
        accepted := by intro e' hc; simp at hc
        refusing := by intro e' hc; simp at hc
        seen := by
          intro cid c hc e' he' hcid
          simp [Sync.entry, hdo] at he'
          exact h.seen cid c hc e' (Or.inl he') hcid
        cidLt := by intro e' he'; simp [hdo] at he'; exact h.cidLt e' he'
        nodup := by simpa [hdo] using h.nodup
        saved := by
          intro x hx
          have := h.saved x hx
          simpa [Kept, stableOutbox, hsv, hdo, hdr] using this }
    cases t with
    | none => exact base _ rfl rfl rfl
    | some x => exact base _ rfl rfl rfl

theorem inv_fault {A : Text} {s s' : State} {l : String} (h : Inv A s) (hs : (l, s') ∈ faultSteps all s) :
    Inv A s' := by
  simp only [faultSteps, List.mem_append] at hs
  rcases hs with hs | hs
  · -- A crash: memory is gone, the disk stays, and opening the copy rewrites
    -- each file with pending edits from its newest entry.
    by_cases hb : s.budget.crash > 0 <;> simp [hb] at hs
    obtain ⟨-, rfl⟩ := hs
    exact {
      histSub := h.histSub
      edSub := by intro e he; simp [restarted] at he
      editing := by simp [restarted]
      saveSub := by intro t e ht; simp [restarted] at ht
      queued := by intro t ht; simp [restarted] at ht
      fileLast := by
        intro _ hne
        simp only [restarted, all_replay, ↓reduceIte] at hne ⊢
        cases hl : s.disk.outbox.getLast? with
        | none => simp [List.getLast?_eq_none_iff] at hl; exact absurd hl hne
        | some e => simp [lastText, hl]
      writing := by intro t u ht; simp [restarted] at ht
      writingDrop := by intro t ht; simp [restarted] at ht
      writingRestore := by intro t x ht; simp [restarted] at ht
      locked := by intro _; rfl
      noted := by intro hh x hn; simp [restarted] at hn
      held := by intro e he; simp [restarted, Sync.entry] at he
      answered := by intro e c hc; simp [restarted] at hc
      accepted := by intro e hc; simp [restarted] at hc
      refusing := by intro e hc; simp [restarted] at hc
      seen := by
        intro cid c hc e he hcid
        simp [restarted, Sync.entry] at he
        exact h.seen cid c hc e (Or.inl he) hcid
      seenLt := h.seenLt
      cidLt := h.cidLt
      nodup := h.nodup
      saved := by
        intro x hx
        rcases h.saved x hx with ⟨e, he, hxe⟩ | hr | hh
        · left
          simp only [stableOutbox, restarted]
          cases hv : s.saving with
          | none => simp only [stableOutbox, hv] at he; exact ⟨e, he, hxe⟩
          | some sv =>
            cases sv with
            | queue t => simp only [stableOutbox, hv] at he; exact ⟨e, he, hxe⟩
            | write t u => simp only [stableOutbox, hv] at he; exact undo_in_outbox h hv he hxe
        · exact Or.inr (Or.inl hr)
        · exact Or.inr (Or.inr hh) }
  · -- The agent commits.
    by_cases hb : s.budget.agent > 0 <;> simp [hb] at hs
    obtain ⟨-, rfl⟩ := hs
    have hhead : Server.headText ⟨s.server.hist ++ [union s.server.headText [s.nextId]],
        s.server.hist.length, s.server.seen⟩ = union s.server.headText [s.nextId] := by
      simp [Server.headText, Server.text]
    have hgrow : ∀ x, x ∈ s.server.headText → x ∈ union s.server.headText [s.nextId] :=
      fun x hx => (mem_union _ _ _).2 (Or.inl hx)
    exact { h with
      histSub := by
        intro c t ht
        rw [hhead]
        simp only [List.getElem?_append] at ht
        split at ht
        · rename_i hlt
          exact fun x hx => hgrow x (h.histSub c t (by simpa [List.getElem?_eq_getElem hlt] using ht) x hx)
        · have hk : c - s.server.hist.length < 1 := by
            have := (List.getElem?_eq_some_iff.1 ht).1; simpa using this
          have : c - s.server.hist.length = 0 := by omega
          simp [this] at ht; subst ht; intro x hx; exact hx
      answered := by intro e c hc; rw [hhead]; exact fun x hx => hgrow x (h.answered e c hc x hx)
      accepted := by intro e hc; rw [hhead]; exact fun x hx => hgrow x (h.accepted e hc x hx)
      seen := by
        intro cid c hc e he hcid
        obtain ⟨h1, h2⟩ := h.seen cid c hc e he hcid
        exact ⟨h1, getElem?_append_old h2⟩
      seenLt := h.seenLt
      saved := by
        intro x hx
        rcases h.saved x hx with he | hr | hh
        · exact Or.inl he
        · exact Or.inr (Or.inl hr)
        · exact Or.inr (Or.inr (by rw [hhead]; exact hgrow x hh)) }

theorem inv_next {A : Text} {s s' : State} {l : String} (h : Inv A s) (hs : (l, s') ∈ next all s) : Inv A s' := by
  simp only [next, List.mem_append] at hs
  rcases hs with ((hs | hs) | hs) | hs
  · exact inv_editor h hs
  · exact inv_saving h hs
  · exact inv_sync h hs
  · exact inv_fault h hs

theorem reachable_inv {b : Budget} {s : State} (h : Reachable all b s) : Inv [] s := by
  induction h with
  | init => exact inv_init b
  | step _ hs ih => exact inv_next ih hs

/-! ## The guarantees -/

/-- With every fix on, an edit the editor was told is saved is always kept:
in the outbox, in `rejected/`, or in the server's head. -/
theorem saved_is_kept {b : Budget} {s : State} (h : Reachable all b s) :
    ∀ x ∈ s.acked, Kept s x :=
  fun x hx => (reachable_inv h).saved x (Or.inr hx)

/-- With every fix on, no step drops a kept edit: not a sync, not a refusal,
not a failed write, not a crash. -/
theorem kept_step {b : Budget} {s s' : State} {l : String} (h : Reachable all b s)
    (hs : (l, s') ∈ next all s) {x : Nat} (hx : Kept s x) : Kept s' x := by
  have hi := reachable_inv h
  have hx' : Inv [x] s :=
    { hi with
      saved := by
        intro y hy
        rcases hy with hy | hy
        · simp at hy; subst hy; exact hx
        · exact hi.saved y (Or.inr hy) }
  exact (inv_next hx' hs).saved x (Or.inl (by simp))

/-- A kept edit is on this Mac's disk (the outbox or `rejected/`) or on the server. -/
theorem kept_is_durable {b : Budget} {s : State} (h : Reachable all b s) {x : Nat} (hx : Kept s x) :
    (∃ e ∈ s.disk.outbox, x ∈ e.text) ∨ (∃ r ∈ s.disk.rejected, x ∈ r.text) ∨ x ∈ s.server.headText := by
  rcases hx with ⟨e, he, hxe⟩ | hr | hh
  · left
    cases hv : s.saving with
    | none => simp only [stableOutbox, hv] at he; exact ⟨e, he, hxe⟩
    | some sv =>
      cases sv with
      | queue t => simp only [stableOutbox, hv] at he; exact ⟨e, he, hxe⟩
      | write t u => simp only [stableOutbox, hv] at he; exact undo_in_outbox (reachable_inv h) hv he hxe
  · exact Or.inr (Or.inl hr)
  · exact Or.inr (Or.inr hh)

end Spaces
