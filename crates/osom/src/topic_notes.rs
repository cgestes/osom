//! A topic's notes: **New note** opens one in the editor, ready to type,
//! and the Notes tab lists them newest first. A note lives in the topic's
//! `notes/` folder (`osom_topics::notes`), and is in the space from its
//! first save: a note left empty is never written. Today's **New note…**
//! asks which topic first.
use super::*;
use margin_core::files::{FileFuture, WriteError};
use margin_editor::{PageFiles, PageSource};
use std::collections::HashSet;

/// A new note's text: an empty title. Enter after the title starts the body.
const NEW_NOTE: &str = "# ";
/// Where its caret starts: in the title.
const NEW_NOTE_CARET: usize = 2;
/// More notes than this get a search field above their list.
const SEARCH_FROM: usize = 5;

impl Ui {
    /// Write a new note of topic `id`, in the editor below its header.
    pub(super) fn new_note(self, id: &str) {
        let pane = Pane::NewNote(id.into(), dates::now_ms());
        if *self.place.peek() == Place::Topic(id.into()) {
            self.open(pane);
        } else {
            self.go_to(Route { pane, ..Route::of(Place::Topic(id.into())) });
        }
    }

    /// Whether there is a space to write in.
    pub(super) fn can_write(&self) -> bool {
        self.live().is_some_and(|l| l.space.is_some())
    }
}

/// The topic header's **New note**.
#[component]
pub(super) fn NewNoteButton(topic: String) -> Element {
    let ui = use_context::<Ui>();
    rsx! {
        Button { id: "topic-new-note", label: "New note", text: "New note", icon: Icon::Pencil,
            disabled: !ui.can_write(), onclick: move |_| ui.new_note(&topic) }
    }
}

/// Today's **New note…**: pick a topic, and the note opens there.
#[component]
pub(super) fn QuickNote() -> Element {
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let items: Vec<ComboboxItem> = ui
        .ws
        .read()
        .as_ref()
        .map(|w| {
            w.all()
                .map(|t| ComboboxItem {
                    value: t.id.clone(),
                    label: t.title.clone(),
                    hint: Some(t.id.clone()),
                    keywords: vec![t.id.clone()],
                    id: Some(format!("today-note-in-{}", t.id)),
                })
                .collect()
        })
        .unwrap_or_default();
    if items.is_empty() || !ui.can_write() {
        return rsx! {};
    }
    rsx! {
        Combobox {
            label: "New note in a topic",
            value_label: "New note…",
            selected: String::new(),
            items,
            open: open(),
            ontoggle: move |o| open.set(o),
            onselect: move |id: String| {
                open.set(false);
                ui.new_note(&id);
            },
            placeholder: "Which topic?",
            trigger_id: "today-new-note",
        }
    }
}

/// A note in a list: its title, the line under it, when it was written.
#[component]
fn NoteItem(note: NoteRow) -> Element {
    let ui = use_context::<Ui>();
    let path = note.path.clone();
    rsx! {
        Row { title: note.title.clone(),
            snippet: (!note.snippet.is_empty()).then(|| note.snippet.clone()),
            trailing: (!note.when.is_empty()).then(|| note.when.clone()),
            onclick: move |_| ui.open(Pane::Doc(path.clone())) }
    }
}

/// The Notes tab: every note of the topic, newest first, with a search
/// field once there are more than a few.
#[component]
pub(super) fn TopicNotes(notes: Vec<NoteRow>) -> Element {
    let query = use_signal(String::new);
    let q = query.read().trim().to_lowercase();
    let shown: Vec<&NoteRow> = notes
        .iter()
        .filter(|n| q.is_empty() || n.search.contains(&q))
        .collect();
    rsx! {
        if notes.len() > SEARCH_FROM {
            div { class: "mb-3", Field { id: "topic-notes-search", value: query, placeholder: "Search notes" } }
        }
        Card { id: "topic-notes",
            Rows { for n in shown.iter() { NoteItem { key: "{n.path}", note: (*n).clone() } } }
            if shown.is_empty() { div { class: EMPTY_SMALL, "No note says “{q}”." } }
        }
    }
}

/// The overview's latest notes.
#[component]
pub(super) fn RecentNotes(notes: Vec<NoteRow>) -> Element {
    let ui = use_context::<Ui>();
    if notes.is_empty() {
        return rsx! {};
    }
    rsx! {
        Card {
            CardTitle { text: "Notes", icon: Icon::Pencil, action: format!("All {} →", notes.len()), onaction: move |_| ui.set_tab(Tab::Notes) }
            Rows { for n in notes.iter().take(3) { NoteItem { key: "{n.path}", note: n.clone() } } }
        }
    }
}

/// A new note of `topic` in the editor, its title ready to type. Its first
/// save names it (`NoteDraft`), and the window reads it after each save, so
/// the Notes tab lists it.
#[component]
pub(super) fn NewNotePane(topic: String, n: u64) -> Element {
    let ui = use_context::<Ui>();
    let open_page = use_open_page(ui);
    // Whether this pane still shows, and the path the note's first save gave
    // it. Once the pane has closed and the note has its path, a window still
    // at its step (it changed layout, and a new pane took the step) shows
    // the note's page instead.
    let open = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(true)));
    let path = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<String>)));
    let step = Pane::NewNote(topic.clone(), n);
    use_drop({
        let (open, path, step) = (open.clone(), path.clone(), step.clone());
        move || {
            open.set(false);
            // Named while it showed: the window moves on after this drop.
            if let Some(path) = path.borrow().clone() {
                spawn_forever(async move { open_named(ui, &step, path) });
            }
        }
    });
    let source = use_hook(move || {
        let space = ui.live()?.space?;
        let draft = NoteDraft::new(space.clone(), &topic);
        let named: margin_editor::Named = std::rc::Rc::new(move |named: String| {
            *path.borrow_mut() = Some(named.clone());
            if !open.get() {
                open_named(ui, &step, named);
            }
        });
        Some(PageSource::new_page(Arc::new(space) as Arc<dyn PageFiles>, Arc::new(move |text: String| draft.name(text))).when_named(named))
    });
    let phone = (ui.phone)();
    let onback = use_leave_pane(ui);
    let Some(source) = source else {
        return rsx! { Banner { text: "There is no space to write the note in.", tone: Tone::Alert } };
    };
    let bar = page_host(&ui, onback, || "New note".into(), "New note".into());
    let options = NotebookOptions { caret: Some(NEW_NOTE_CARET), ..Default::default() };
    rsx! {
        div { id: "new-note", class: if phone { PHONE_DOC } else { DOC_PANE }, onkeydown: router::keep_history_keys,
            {source_editor(&ui, "new-note", NEW_NOTE.into(), Some(source), bar, open_page, options)}
        }
    }
}

/// A new note (its `step`) was written at `path`: a window still at that
/// step shows the note's page.
fn open_named(ui: Ui, step: &Pane, path: String) {
    if ui.route().pane == *step {
        ui.replace(Route { pane: Pane::Doc(path), ..ui.route() });
    }
}

/// A note not in the space yet. Its first save, with something in it, names
/// it after its title and the time it was started (`model::new_note_path`),
/// in the topic's notes folder where no file is; the editor writes it there,
/// and its later saves and its comments go there too. Until then, nothing is
/// written: an empty note leaves nothing behind.
struct NoteDraft {
    space: hub::Space,
    topic: String,
    /// When it was started, in local time: `2026-11-30 14:32`.
    stamp: String,
}

impl NoteDraft {
    fn new(space: hub::Space, topic: &str) -> Self {
        Self {
            space,
            topic: topic.into(),
            stamp: { let now = dates::now(); dates::local_datetime(now, hub::local_tz_offset_secs(now)) },
        }
    }

    /// Where the first save of `text` goes; an empty note is refused.
    fn name(&self, text: String) -> FileFuture<Result<String, WriteError>> {
        let (space, topic, stamp) = (self.space.clone(), self.topic.clone(), self.stamp.clone());
        Box::pin(async move {
            if model::is_blank_note(&text) {
                return Err(WriteError::Failed("Write something first: an empty note is not kept.".into()));
            }
            let files = space.list().await.map_err(WriteError::Failed)?;
            let folder = model::notes_folder(&files, &topic);
            // Case is ignored: on a Mac, `Tyres.md` is `tyres.md`.
            let mut taken: HashSet<String> = files.into_iter().map(|f| f.name.to_lowercase()).collect();
            // Reading the name also tells a browser the version it is absent
            // at, which the editor's write of it goes on.
            loop {
                let path = model::new_note_path(&folder, &stamp, &text, |p| taken.contains(&p.to_lowercase()));
                match space.read_optional(&path).await.map_err(WriteError::Failed)? {
                    None => return Ok(path),
                    Some(_) => taken.insert(path.to_lowercase()),
                };
            }
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::test_support::window;
    use dioxus_native::DioxusDocument;
    use margin_editor::testing::{backspace_text, click, commit_text, has, press, render, select, settle, tap, text, value};
    use osom_hub::{SpaceApi, spaces::Replica};
    use std::time::Duration;

    /// The window, `size` big, on `space`, a copy kept on this Mac.
    fn window_on(space: &hub::Space, start: Start, size: (u32, u32)) -> DioxusDocument {
        let doc = window(start, size);
        let space = space.clone();
        doc.vdom.in_scope(ScopeId::APP, || {
            let mut ui = consume_context::<Ui>();
            ui.error.set(None);
            ui.live.set(Some(Live {
                endpoints: Endpoints::new("home", "http://127.0.0.1:1", "test"),
                space: Some(space.clone()),
                zc: Arc::new(hub::ZeroClaw::new("http://127.0.0.1:1", None)),
            }));
            // The window hears of each save from the space.
            ui.start_sync.call(Some(space));
            ui.refresh.call(());
        });
        doc
    }

    fn notes_of(doc: &DioxusDocument, topic: &str) -> Option<usize> {
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().ws.peek().as_ref()?.find(topic).map(|t| t.notes.len()))
    }

    /// Command-S, as the Mac's keyboard sends it.
    fn command_s(doc: &mut DioxusDocument) {
        use blitz_dom::Document;
        use blitz_traits::events::{BlitzKeyEvent, KeyState, UiEvent};
        doc.handle_ui_event(UiEvent::KeyDown(BlitzKeyEvent {
            key: Key::Character("s".into()),
            modifiers: Modifiers::META,
            code: Code::KeyS,
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: None,
        }));
        render(doc);
    }

    fn notes_on_disk(space: &hub::Space) -> Vec<String> {
        let files = hub::block_on(space.list()).unwrap();
        files.into_iter().map(|f| f.name).filter(|n| n.starts_with("car/notes/")).collect()
    }

    #[test]
    fn a_new_note_is_written_on_its_first_save_and_listed_first() {
        let dir = tempfile::tempdir().unwrap();
        let space = hub::Space::with(Replica::open(dir.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
        hub::block_on(async {
            space.write("car/README.md", "# Car\n", None).await.unwrap();
            space.write("car/notes/2020-01-02-0900-tyres.md", "# Tyres\n\nFront left is low.\n", None).await.unwrap();
        });
        let mut doc = window_on(&space, Start::new(Some("car"), Some("notes"), None), (1320, 860));
        settle(&mut doc, Duration::from_secs(10), |doc| notes_of(doc, "car") == Some(1));
        render(&mut doc);
        let list = text(&doc, "topic-notes");
        assert!(list.contains("Tyres") && list.contains("Front left is low.") && list.contains("2 Jan 2020 · 09:00"), "{list}");

        // A note emptied again is not saved, and leaves nothing behind.
        tap(&mut doc, "topic-new-note");
        assert!(has(&doc, "new-note"));
        commit_text(&mut doc, "x");
        backspace_text(&mut doc);
        assert!(text(&doc, "new-note").contains("Edited"), "{}", text(&doc, "mode-bar"));
        tap(&mut doc, "save-page");
        settle(&mut doc, Duration::from_secs(5), |doc| text(doc, "new-note").contains("not kept"));
        assert!(text(&doc, "new-note").contains("an empty note is not kept"));
        tap(&mut doc, "doc-back");
        assert!(has(&doc, "topic-notes") && !has(&doc, "new-note"));
        assert_eq!(notes_on_disk(&space).len(), 1);

        // A new note opens with the caret in its title.
        tap(&mut doc, "topic-new-note");
        commit_text(&mut doc, "Call the garage");
        press(&mut doc, Key::Named(NamedKey::Enter), false);
        commit_text(&mut doc, "Ask about the tyres.");
        assert!(text(&doc, "new-note").contains("Edited"));
        tap(&mut doc, "save-page");
        settle(&mut doc, Duration::from_secs(10), |doc| notes_of(doc, "car") == Some(2));
        let written: Vec<String> = notes_on_disk(&space).into_iter().filter(|n| n.ends_with("-call-the-garage.md")).collect();
        assert_eq!(written.len(), 1, "{written:?}");
        assert_eq!(hub::block_on(space.read(&written[0])).unwrap().text, "# Call the garage\nAsk about the tyres.");

        // Back in the text, Command-S saves to the same file.
        let end = value(&doc, "note-body").len();
        click(&mut doc, "note-body");
        select(&doc, "note-body", [end; 2]);
        commit_text(&mut doc, " Tuesday.");
        assert!(text(&doc, "new-note").contains("Edited"));
        command_s(&mut doc);
        settle(&mut doc, Duration::from_secs(10), |_| hub::block_on(space.read(&written[0])).unwrap().text.ends_with("Tuesday."));
        assert_eq!(notes_on_disk(&space).len(), 2);

        // A comment on it is kept beside it, in a file that names it.
        margin_editor::testing::comment_on(&mut doc, "Ask about the tyres.", "Which garage?");
        let comments = margin_core::comments::sidecar_path(&written[0]);
        let saved = || hub::block_on(space.read_optional(&comments)).unwrap().and_then(|f| margin_core::comments::Sidecar::parse(&f.text).ok());
        settle(&mut doc, Duration::from_secs(10), |_| saved().is_some_and(|s| !s.threads.is_empty()));
        let saved = saved().unwrap();
        assert_eq!(saved.page, written[0]);
        assert_eq!(saved.threads[0].anchor.exact, "Ask about the tyres.");

        tap(&mut doc, "doc-back");
        settle(&mut doc, Duration::from_secs(5), |doc| has(doc, "topic-notes") && text(doc, "topic-notes").contains("Tuesday"));
        let list = text(&doc, "topic-notes");
        let (new, old) = (list.find("Call the garage").unwrap(), list.find("Tyres").unwrap());
        assert!(new < old, "newest first: {list}");
        assert!(list.contains("Ask about the tyres. Tuesday."), "{list}");

        // Today asks which topic, then opens the note there.
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().go(Place::Today));
        render(&mut doc);
        tap(&mut doc, "today-new-note");
        tap(&mut doc, "today-note-in-car");
        assert!(has(&doc, "new-note"));
        doc.vdom.in_scope(ScopeId::APP, || assert_eq!(*consume_context::<Ui>().place.peek(), Place::Topic("car".into())));
    }

    #[test]
    fn history_keys_typed_in_a_new_note_stay_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let space = hub::Space::with(Replica::open(dir.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
        hub::block_on(space.write("car/README.md", "# Car\n", None)).unwrap();
        let mut doc = window_on(&space, Start::new(Some("today"), None, None), (1320, 860));
        settle(&mut doc, Duration::from_secs(10), |doc| notes_of(doc, "car") == Some(0));
        doc.vdom.in_scope(ScopeId::APP, || consume_context::<Ui>().new_note("car"));
        render(&mut doc);
        commit_text(&mut doc, "Call the garage");
        crate::test_support::command(&mut doc, "[");
        assert!(has(&doc, "new-note"), "⌘[ in the text keeps the note open");
        assert!(text(&doc, "new-note").contains("Call the garage"));
    }

    /// Paint the notes views of a sample space into `target/topics-shots`.
    /// `cargo test -p osom notes_shots -- --ignored --nocapture`
    #[test]
    #[ignore = "writes screenshots"]
    fn notes_shots() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root").join("target/topics-shots");
        let tmp = tempfile::tempdir().unwrap();
        let space = hub::Space::with(Replica::open(tmp.path(), "Osom (test)").unwrap(), SpaceApi::new("http://127.0.0.1:1", "home", None));
        hub::block_on(async {
            space.write("car/README.md", "# Car — Mazda 3\n\nThe family car.\n", None).await.unwrap();
            space.write("car/log.md", "# Log\n", None).await.unwrap();
            for (name, text) in [
                ("2026-11-30-1432-call-the-garage", "# Call the garage\n\nAsk about the front-left tyre and the WOF slot on Tuesday.\n"),
                ("2026-11-28-0915-insurance-renewal", "# Insurance renewal\n\n- [ ] Compare MACIF and Matmut quotes\n"),
                ("2026-11-02-1800-trip-mileage", "# Trip mileage\n\nLyon → Annecy: 142 km, 9.1 L.\n"),
            ] {
                space.write(&format!("car/notes/{name}.md"), text, None).await.unwrap();
            }
        });
        for (name, size, open, tab, new) in [
            ("notes-tab", (1320, 860), "car", "notes", false),
            ("notes-overview", (1320, 860), "car", "overview", false),
            ("notes-new", (1320, 860), "car", "notes", true),
            ("notes-today", (1320, 860), "today", "", false),
            ("notes-phone", (390, 844), "car", "notes", false),
            ("notes-phone-new", (390, 844), "car", "notes", true),
        ] {
            let mut doc = window_on(&space, Start::new(Some(open), Some(tab), None), size);
            settle(&mut doc, Duration::from_secs(10), |doc| notes_of(doc, "car") == Some(3));
            render(&mut doc);
            if new {
                tap(&mut doc, "topic-new-note");
                commit_text(&mut doc, "Tyres");
            }
            render(&mut doc);
            margin_ui::testing::write_png(&doc, dir.join(format!("{name}.png")));
        }
    }
}
