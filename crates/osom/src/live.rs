//! Where the Topics window's data comes from: the live space and agent,
//! built into a `view::Workspace`.
use crate::view::*;
use futures_util::stream::{self, StreamExt};
use margin_core::{dates, heading};
use osom_hub::{AgentChat, Endpoints, Page, Space, Status, ZeroClaw};
use osom_topics::{self as model, Kind, Origin, Reminder, Session, SpaceFile, Topic, calendar};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

/// The space and the agent, once configured. `space` is `None` when the
/// gateway has no active space selected yet.
#[derive(Clone)]
pub(super) struct Live {
    pub endpoints: Endpoints,
    pub space: Option<Space>,
    pub zc: Arc<ZeroClaw>,
    /// Who answers its chats: the gateway's agent, or in a test a stand-in.
    pub agent: Arc<dyn AgentChat>,
}

impl Live {
    pub fn new(endpoints: Endpoints) -> Result<Self, String> {
        endpoints.account()?;
        let space = if endpoints.space.trim().is_empty() {
            None
        } else {
            Some(Space::open(&endpoints)?)
        };
        let zc = Arc::new(endpoints.zeroclaw());
        Ok(Self::of(endpoints, space, zc))
    }

    /// `space` of the gateway `zc`, whose agent answers its chats.
    pub fn of(endpoints: Endpoints, space: Option<Space>, zc: Arc<ZeroClaw>) -> Self {
        Self { agent: zc.clone(), endpoints, space, zc }
    }

    /// Who answers the topic chat.
    pub fn agent(&self) -> Arc<dyn AgentChat> {
        self.agent.clone()
    }

    /// The topic chat's agent alias.
    pub fn alias(&self) -> String {
        self.endpoints.agent.clone()
    }

    /// Whether this device has paired with ZeroClaw.
    pub fn paired(&self) -> bool {
        self.zc.paired()
    }
}

/// Which space `endpoints` shows, whatever the case of its id: one gateway's
/// spaces are told apart by id, two gateways' by address. What the window
/// keeps of each space (`answers`, `parked`, the loader's last loads) is
/// filed under it.
pub(super) fn space_key(endpoints: &Endpoints) -> String {
    format!("{}\n{}", endpoints.zeroclaw, endpoints.space.to_ascii_lowercase())
}

/// Concurrent requests the loader keeps in flight at once (matches `osom-hub`'s pool).
const WORKERS: usize = 8;

/// The notes of each topic read for their title and first line, newest
/// first. The Mac reads its own copy; a browser asks the server for each, so
/// it reads the latest only, and older notes are titled after their names.
const NOTES_READ: usize = if cfg!(target_arch = "wasm32") { 100 } else { usize::MAX };

/// What a load reads the space through: the space, or in a test a wrapper
/// that counts the reads.
pub(super) trait ReadSpace {
    async fn list(&self) -> Result<Vec<SpaceFile>, String>;
    async fn read_optional(&self, path: &str) -> Result<Option<Page>, String>;
    /// The copy was never fully pulled (never, in a browser).
    fn never_synced(&self) -> bool;
}

impl ReadSpace for Space {
    async fn list(&self) -> Result<Vec<SpaceFile>, String> {
        Space::list(self).await
    }

    async fn read_optional(&self, path: &str) -> Result<Option<Page>, String> {
        Space::read_optional(self, path).await
    }

    fn never_synced(&self) -> bool {
        self.status().never_synced
    }
}

/// The space as a load read it, for the next load to start from: the
/// listing, and each page read with the version its listing entry had
/// before the read. A page is never older than its version, so a later
/// listing with the same version means the same page: the next load reads
/// only the pages whose version changed, and the new ones.
#[derive(Clone, Default)]
pub(super) struct Snapshot {
    files: Vec<SpaceFile>,
    pages: HashMap<String, Kept>,
}

/// A page read, and the version its listing entry had before.
#[derive(Clone)]
struct Kept {
    /// `None` when the listing gave none: read it again next time.
    version: Option<String>,
    page: Arc<Page>,
}

/// The version of a page this device saved, read again since, until the
/// next listing: no listing gives it, so that one reads the page again.
const SAVED_HERE: &str = "saved here";

/// Everything read from the space.
#[derive(Default)]
struct SpaceData {
    topics: Vec<Topic>,
    /// The space README, which holds the channel map.
    readme: Option<Page>,
    routes: Vec<model::Route>,
    /// Topics waiting for the Telegram group Osom asked for.
    requests: Vec<model::GroupRequest>,
    reminders: Vec<Reminder>,
    /// Listed agenda pages still unreadable after a retry.
    agenda_errors: Vec<(String, String)>,
    /// A reminders page is unreadable, or none is here because the copy was
    /// never fully pulled.
    reminders_unavailable: bool,
    /// Registry pages → relationship (`people/alex-sample.md` → `Partner`).
    relations: HashMap<String, String>,
    sizes: HashMap<String, u64>,
    /// The listing and the pages, for the next load.
    read: Snapshot,
}

impl SpaceData {
    fn page(&self, path: &str) -> Option<&Page> {
        self.read.pages.get(path).map(|kept| &*kept.page)
    }
}

/// Put `paths` in `pages`: each listed one from `before` when its version
/// is still the listed one, else read now (concurrently; one that fails is
/// left out). An unlisted path is not in the space.
async fn keep_or_read(
    space: &impl ReadSpace,
    listed: &HashMap<&str, Option<&str>>,
    before: &HashMap<String, Kept>,
    pages: &mut HashMap<String, Kept>,
    paths: impl IntoIterator<Item = String>,
) {
    let (mut unread, mut seen) = (Vec::new(), HashSet::new());
    for path in paths {
        let Some(&version) = listed.get(path.as_str()) else { continue };
        if pages.contains_key(&path) || !seen.insert(path.clone()) {
            continue;
        }
        match before.get(&path) {
            Some(kept) if version.is_some() && kept.version.as_deref() == version => {
                pages.insert(path, kept.clone());
            }
            _ => unread.push(path),
        }
    }
    let read: Vec<(String, Page)> = stream::iter(unread)
        .map(|path| async move { space.read_optional(&path).await.ok().flatten().map(|page| (path, page)) })
        .buffer_unordered(WORKERS)
        .filter_map(|read| async move { read })
        .collect()
        .await;
    for (path, page) in read {
        let version = listed.get(path.as_str()).copied().flatten().map(str::to_string);
        pages.insert(path, Kept { version, page: Arc::new(page) });
    }
}

/// The space from its listing `files`: the pages the workspace shows, each
/// kept from `before` when it did not change (`keep_or_read`).
async fn gather(space: &impl ReadSpace, files: Vec<SpaceFile>, before: &HashMap<String, Kept>) -> SpaceData {
    let listed: HashMap<&str, Option<&str>> = files.iter().map(|f| (f.name.as_str(), f.version.as_deref())).collect();
    let mut pages = HashMap::new();
    // The README first: its channel map routes pages to topics.
    keep_or_read(space, &listed, before, &mut pages, ["README.md".to_string()]).await;
    let readme = pages.get("README.md").map(|kept| Page::clone(&kept.page));
    let map = readme.as_ref().map_or("", |p| p.text.as_str());
    let (routes, requests) = (model::routes(map), model::group_requests(map));
    let mut topics = model::topics(&files, &routes);
    let mut agenda: Vec<String> = files
        .iter()
        .map(|f| f.name.clone())
        .filter(|name| model::is_reminders_page(name) || name == model::PLANNING_PAGE)
        .collect();
    agenda.sort_unstable();
    let wanted: Vec<String> = model::all(&topics)
        .into_iter()
        .flat_map(|t| t.files.iter().chain(t.notes.iter().take(NOTES_READ)).cloned())
        .filter(|f| f.ends_with(".md"))
        .chain(agenda.iter().cloned())
        .collect();
    keep_or_read(space, &listed, before, &mut pages, wanted).await;
    // A listed agenda page that failed to read gets one more try.
    let mut agenda_errors = Vec::new();
    for path in agenda {
        if pages.contains_key(&path) {
            continue;
        }
        match space.read_optional(&path).await {
            Ok(Some(page)) => {
                let version = listed.get(path.as_str()).copied().flatten().map(str::to_string);
                pages.insert(path, Kept { version, page: Arc::new(page) });
            }
            Ok(None) => {} // Deleted between the listing and the read.
            Err(error) => agenda_errors.push((path, error)),
        }
    }
    // Unreadable, or not on this Mac yet because the copy was never fully pulled.
    let reminders_unavailable = agenda_errors.iter().any(|(path, _)| model::is_reminders_page(path))
        || (!pages.keys().any(|p| model::is_reminders_page(p)) && space.never_synced());
    // Every topic's reminders, and the space-wide page of older spaces.
    let mut reminder_pages: Vec<&Page> = pages.values().map(|kept| &*kept.page).filter(|p| model::is_reminders_page(&p.path)).collect();
    reminder_pages.sort_by(|a, b| a.path.cmp(&b.path));
    let reminders = reminder_pages
        .into_iter()
        .flat_map(|p| model::reminders_in(&p.path, &p.text))
        .collect();
    model::retitle_all(&mut topics, &|p| pages.get(p).map(|kept| kept.page.text.as_str()));
    let relations = model::REGISTRIES
        .iter()
        .filter_map(|folder| Some(model::relations(&pages.get(&format!("{folder}/README.md"))?.page.text, folder)))
        .flatten()
        .collect();
    SpaceData {
        topics,
        readme,
        routes,
        requests,
        reminders,
        reminders_unavailable,
        agenda_errors,
        relations,
        sizes: files.iter().map(|f| (f.name.clone(), f.size)).collect(),
        read: Snapshot { files, pages },
    }
}

/// Read the space, keeping the pages of `before` that did not change: on
/// the Mac from its copy on disk (the network is the sync's job), in a
/// browser from the server.
async fn load_space(space: &impl ReadSpace, before: &Snapshot) -> Result<SpaceData, String> {
    let files = space.list().await?;
    Ok(gather(space, files, &before.pages).await)
}

/// The space after this device saved `saved`: those pages read again, and
/// the listing too when one of them is new or gone; every other page kept.
/// Paths are compared as spelled: one spelled otherwise than its listing
/// entry counts as new, and the listing settles it.
async fn refresh_space(space: &impl ReadSpace, before: &Snapshot, saved: &[String]) -> Result<SpaceData, String> {
    let listed: HashSet<&str> = before.files.iter().map(|f| f.name.as_str()).collect();
    if saved.iter().any(|path| !listed.contains(path.as_str())) {
        // The listing first, so that the new page read after it is not
        // older than its version.
        return load_space(space, before).await;
    }
    let read: Vec<(String, Result<Option<Page>, String>)> = stream::iter(saved.iter().cloned())
        .map(|path| async move {
            let page = space.read_optional(&path).await;
            (path, page)
        })
        .buffer_unordered(WORKERS)
        .collect()
        .await;
    if read.iter().any(|(_, page)| matches!(page, Ok(None))) {
        return load_space(space, before).await; // A file is gone.
    }
    let (mut files, mut pages) = (before.files.clone(), before.pages.clone());
    for (path, page) in read {
        let file = files.iter_mut().find(|f| f.name == path);
        match page {
            Ok(Some(page)) => {
                if let Some(file) = file {
                    file.size = page.text.len() as u64;
                }
                pages.insert(path, Kept { version: Some(SAVED_HERE.into()), page: Arc::new(page) });
            }
            // Unreadable now: the gathering below tries once more.
            _ => {
                pages.remove(&path);
            }
        }
    }
    for file in files.iter_mut().filter(|f| saved.contains(&f.name)) {
        file.version = Some(SAVED_HERE.into());
    }
    Ok(gather(space, files, &pages).await)
}

/// The conversations ZeroClaw keeps, with what was said in each.
#[derive(Default)]
pub(super) struct Chats {
    sessions: Vec<Session>,
    turns: HashMap<String, Vec<ChatLine>>,
}

/// The conversations of `agents` (the space's agent and its review agent),
/// and those ZeroClaw names no agent for: one gateway answers every space,
/// and another space's are not this one's to show. One that has not moved
/// since `earlier` (as many messages, the same last activity) keeps what
/// was read of it then; the others are read.
async fn load_chats(zc: &ZeroClaw, agents: &[&str], earlier: Option<&Chats>) -> Result<Chats, String> {
    let mut sessions = zc.sessions().await?;
    sessions.retain(|s| s.agent_alias.as_deref().is_none_or(|a| agents.contains(&a)));
    let kept = |s: &Session| {
        let e = earlier?;
        let was = e.sessions.iter().find(|w| w.key() == s.key())?;
        (was.message_count == s.message_count && was.last_activity == s.last_activity).then(|| e.turns.get(s.key()).cloned())?
    };
    let mut turns = HashMap::new();
    let mut keys = Vec::new();
    for s in sessions.iter().filter(|x| x.message_count > 0) {
        match kept(s) {
            Some(lines) => {
                turns.insert(s.key().to_string(), lines);
            }
            None => keys.push(s.key().to_string()),
        }
    }
    let read: Vec<(String, Vec<ChatLine>)> = stream::iter(keys)
        .map(|key| async move { zc.messages(&key).await.ok().map(|m| (key, model::transcript(&m))) })
        .buffer_unordered(WORKERS)
        .filter_map(|item| async move { item })
        .collect()
        .await;
    turns.extend(read);
    Ok(Chats { sessions, turns })
}

/// A finished load: the workspace, the transcripts behind its threads, and
/// what could not be read.
pub(super) struct Loaded {
    pub ws: Workspace,
    /// The transcripts read this time; `None` when the load reused them.
    pub turns: Option<HashMap<String, Vec<ChatLine>>>,
    /// The conversations the workspace was built from, for a later load
    /// that reads only the space.
    pub chats: Arc<Chats>,
    /// The space as read, for the next load to start from.
    pub read: Snapshot,
    pub warning: Option<String>,
}

/// Read the space and the agent's conversations concurrently, and build the
/// workspace (one shared async loader for both native and wasm32). Pages
/// whose listing entry did not change since `before` are not read again.
/// With `reuse`, read only the space: an edit of the space changes nothing
/// in ZeroClaw. Otherwise read only the conversations that moved since
/// `earlier`.
pub(super) async fn load(live: &Live, reuse: Option<Arc<Chats>>, before: &Snapshot, earlier: Option<&Chats>) -> Result<Loaded, String> {
    let space = live.space.as_ref().ok_or_else(|| "No active space selected.".to_string())?;
    let fresh = reuse.is_none();
    let chats_fut = async {
        match reuse {
            Some(chats) => Ok(chats),
            None if live.zc.paired() => load_chats(&live.zc, &[&live.endpoints.agent, &live.endpoints.comment_agent], earlier).await.map(Arc::new),
            None => Ok(Arc::default()),
        }
    };
    let (data, chats) = futures_util::future::join(load_space(space, before), chats_fut).await;
    let data = data.map_err(|e| format!("Space: {e}"))?;
    let (chats, warning) = match chats {
        Ok(c) => (c, None),
        Err(e) => (Arc::default(), Some(format!("ZeroClaw: {e}"))),
    };
    Ok(finish(live, space, data, chats, fresh, warning).await)
}

/// Show what this device saved (`saved`, from `hub::Changed::Saved`): read
/// those pages again (`refresh_space`), and build the workspace from them,
/// the other pages of `before` and the conversations of the last load.
pub(super) async fn load_saved(live: &Live, chats: Arc<Chats>, before: &Snapshot, saved: &[String]) -> Result<Loaded, String> {
    let space = live.space.as_ref().ok_or_else(|| "No active space selected.".to_string())?;
    let data = refresh_space(space, before, saved).await.map_err(|e| format!("Space: {e}"))?;
    Ok(finish(live, space, data, chats, false, None).await)
}

/// The workspace from what a load read.
async fn finish(live: &Live, space: &Space, mut data: SpaceData, chats: Arc<Chats>, fresh: bool, warning: Option<String>) -> Loaded {
    let link_error = link_groups(space, &live.alias(), &mut data, &chats).await.err();
    let ws = live_workspace(&data, &chats, live, dates::now());
    let warnings: Vec<_> = data
        .agenda_errors
        .into_iter()
        .map(|(path, error)| format!("Could not read {path} ({error})"))
        .chain(warning)
        .chain(link_error)
        .collect();
    Loaded {
        ws,
        turns: fresh.then(|| chats.turns.clone()),
        chats,
        read: data.read,
        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
    }
}

/// Put each Telegram group the user made for a topic into the space
/// README's channel map (see `osom_topics::telegram`). A save that fails is
/// tried again on the next load.
async fn link_groups(space: &Space, agent: &str, data: &mut SpaceData, chats: &Chats) -> Result<(), String> {
    let Some(readme) = data.readme.as_ref().filter(|_| !data.requests.is_empty()) else { return Ok(()) };
    let shared = model::shared_chats(&chats.sessions, agent, |key| chats.turns.get(key).map(Vec::as_slice));
    let mut text = readme.text.clone();
    for (request, chat) in model::answered_requests(&data.requests, &shared) {
        if let Some(linked) = model::link_group(&text, &request, &chat.chat_id, &chat.title) {
            text = linked;
        }
    }
    if text == readme.text {
        return Ok(());
    }
    let etag = space
        .write("README.md", &text, readme.etag.as_deref())
        .await
        .map_err(|e| format!("Could not link a Telegram group in README.md ({e})"))?;
    data.routes = model::routes(&text);
    data.requests = model::group_requests(&text);
    data.readme = Some(Page { etag: Some(etag), text, ..readme.clone() });
    Ok(())
}

/// What the window says about the space's sync, when anything needs
/// saying. `rejected` is where refused edits are kept. When the gateway
/// can't be used (`explained`), the window says why elsewhere: a sync that
/// fails then is no news, unless the space has never reached this device.
pub(super) fn sync_warning(status: &Status, rejected: Option<&Path>, explained: bool) -> Option<String> {
    let mut lines = Vec::new();
    let device = crate::connection_settings::device_noun();
    match &status.offline {
        Some(_) if explained && status.never_synced => {
            lines.push(format!("The space is not on {device} yet: it comes once the gateway answers."));
        }
        Some(_) if explained => {}
        Some(why) if status.never_synced => lines.push(format!("The space is not on {device} yet: {why}")),
        Some(why) => lines.push(format!("Showing {device}'s copy of the space; it could not sync: {why}")),
        None => {}
    }
    let kept = rejected.map(|d| format!("; kept in {}", d.display())).unwrap_or_default();
    match status.rejected {
        0 => {}
        1 => lines.push(format!("The server refused an edit{kept}.")),
        n => lines.push(format!("The server refused {n} edits{kept}.")),
    }
    if !status.conflicts.is_empty() {
        lines.push(format!("Edited in two places at once, both versions kept: {}.", status.conflicts.join(", ")));
    }
    if !status.skipped.is_empty() {
        lines.push(format!("Not copied to this Mac (names it can't store): {}.", status.skipped.join(", ")));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn icon_for(t: &Topic, relation: &str) -> (Icon, Hue) {
    let rel = relation.to_ascii_lowercase();
    if t.kind == Kind::Page {
        return if ["wife", "husband", "partner"].iter().any(|r| rel.contains(r)) {
            (Icon::Heart, Hue::Plum)
        } else {
            (Icon::Person, Hue::Pine)
        };
    }
    match model::basename(&t.id) {
        "car" | "mazda" => (Icon::Car, Hue::Slate),
        "wedding" | "weddings" => (Icon::Rings, Hue::Rose),
        "house" | "home" => (Icon::Home, Hue::Clay),
        "modular" => (Icon::Sliders, Hue::Ochre),
        "people" => (Icon::Users, Hue::Pine),
        "pregnancy" | "baby" => (Icon::Sprout, Hue::Plum),
        "dm" => (Icon::Chat, Hue::Slate),
        _ => (Icon::Folder, Hue::Ochre),
    }
}

/// A topic the window shows before the next load reads it: a new folder
/// with only its README.
pub(super) fn new_topic_view(id: &str, title: &str) -> TopicView {
    let topic = Topic {
        id: id.into(),
        title: title.into(),
        subtitle: String::new(),
        kind: Kind::Folder,
        files: vec![format!("{id}/README.md")],
        notes: Vec::new(),
        children: Vec::new(),
    };
    let (icon, hue) = icon_for(&topic, "");
    let vault_path = format!("{id}/");
    TopicView {
        id: id.into(),
        title: title.into(),
        icon,
        hue,
        overview_path: Some(format!("{id}/README.md")),
        chat_context: model::chat_context(title, &vault_path, 0, 0),
        vault_path,
        ..Default::default()
    }
}

fn kind_of(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "md" => "MD",
        "pdf" => "PDF",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" => "IMG",
        _ => "FILE",
    }
}

/// What every topic of one load shares.
struct Cx<'a> {
    data: &'a SpaceData,
    chats: &'a Chats,
    /// The topic each reminder belongs to, by index.
    owners: Vec<Option<&'a str>>,
    /// Where reminders go, from the README's channel map and its
    /// "Reminders → chat" table.
    destinations: model::Destinations,
    now: i64,
}

impl<'a> Cx<'a> {
    fn new(data: &'a SpaceData, chats: &'a Chats, now: i64) -> Self {
        Self {
            data,
            chats,
            owners: data.reminders.iter().map(|r| r.owner(&data.topics)).collect(),
            destinations: model::Destinations::new(data.readme.as_ref().map_or("", |p| p.text.as_str()), None),
            now,
        }
    }

    /// Where `r`'s pings go, as the Calendar says it.
    fn delivery(&self, r: &Reminder) -> String {
        let d = self.destinations.deliver(model::reminder_folder(&r.source), &r.deliver_to);
        match d.unknown {
            Some(asked) => format!("{} · “{asked}” is not a known chat", d.label),
            None => d.label,
        }
    }
}

fn live_topic(t: &Topic, cx: &Cx) -> TopicView {
    let d = cx.data;
    let relation = d.relations.get(&format!("{}.md", t.id)).cloned().unwrap_or_default();
    let (icon, hue) = icon_for(t, &relation);
    let home = t.home().and_then(|h| d.page(h));
    let mut reminders: Vec<(usize, &Reminder)> = d
        .reminders
        .iter()
        .enumerate()
        .filter(|(_, r)| r.open() && r.concerns(t))
        .collect();
    reminders.sort_by(|a, b| a.1.due().cmp(b.1.due()));
    let next = reminders
        .first()
        .map(|(_, r)| format!("{} · {}", r.what, calendar::day_month(r.due())))
        .unwrap_or_default();
    let agenda: Vec<Agenda> = reminders
        .iter()
        .map(|&(i, r)| Agenda {
            title: r.what.clone(),
            repeats: r.repeats(),
            deliver_to: cx.delivery(r),
            detail: format!("{} · deadline {}", r.status, r.deadline),
            tag: r.id.clone(),
            sort: r.due().into(),
            notes: r.notes.clone(),
            primary: cx.owners[i] == Some(t.id.as_str()),
        })
        .collect();
    let threads = model::threads(t, &d.routes, &cx.chats.sessions)
        .iter()
        .map(|th| thread_row(th, cx.now, cx.chats.turns.get(th.session.key())))
        .collect();
    let questions = t
        .file("questions.md")
        .and_then(|p| d.page(p))
        .map(|p| model::questions(&p.text))
        .unwrap_or_default();
    let docs = t
        .docs()
        .map(|f| {
            let size = kb(d.sizes.get(f).copied().unwrap_or(0));
            DocRow {
                kind: kind_of(f).into(),
                name: model::basename(f).into(),
                meta: match d.page(f).and_then(|p| heading::page_title(&p.text)) {
                    Some(h) => format!("{h} · {size}"),
                    None => size,
                },
                path: f.ends_with(".md").then(|| f.into()),
            }
        })
        .collect();
    let lists = t
        .home()
        .into_iter()
        .chain(t.docs())
        .filter_map(|f| d.page(f))
        .filter_map(|page| {
            let items = model::tasks(&page.text);
            let title = heading::page_title(&page.text).unwrap_or(&page.path).to_string();
            let lower = title.to_lowercase();
            (!items.is_empty()).then(|| Checklist {
                shopping: lower.contains("grocer") || lower.contains("shopping"),
                meta: page.path.clone(),
                path: Some(page.path.clone()),
                title,
                items,
            })
        })
        .collect();
    let vault_path = match t.kind {
        Kind::Folder => format!("{}/", t.id),
        Kind::Page => format!("{}.md", t.id),
    };
    TopicView {
        id: t.id.clone(),
        title: t.title.clone(),
        subtitle: if relation.is_empty() { t.subtitle.clone() } else { relation },
        icon,
        hue,
        next,
        overview_path: home.map(|p| p.path.clone()),
        chat_context: model::chat_context(
            &t.title,
            &vault_path,
            agenda.len(),
            questions.iter().filter(|q| q.open).count(),
        ),
        agenda,
        threads,
        docs,
        notes: note_rows(t, d, &dates::iso_date(cx.now)),
        lists,
        questions,
        vault_path,
        telegram: telegram_links(&d.routes, &t.id),
        telegram_requested: d.requests.iter().any(|r| r.topic == t.id),
        reminders_to: (t.kind == Kind::Folder).then(|| ReminderChats {
            automatic: cx.destinations.automatic(&t.id).label,
            chosen: cx.destinations.chosen(&t.id).map(str::to_owned),
        }),
        children: t.children.iter().map(|c| live_topic(c, cx)).collect(),
        ..Default::default()
    }
}

/// A topic's notes, newest first: each titled by its first line, else by
/// its file's name when it was not read or has nothing in it yet.
fn note_rows(t: &Topic, d: &SpaceData, today: &str) -> Vec<NoteRow> {
    t.notes
        .iter()
        .map(|path| {
            let name = model::note_name(path);
            let text = d.page(path).map_or("", |p| p.text.as_str());
            let (title, snippet) = model::note_summary(text);
            let title = if title.is_empty() { name.title() } else { title };
            NoteRow {
                search: format!("{title}\n{snippet}\n{text}").to_lowercase().into(),
                path: path.clone(),
                title,
                snippet,
                when: name.when(today),
            }
        })
        .collect()
}

/// The first line of some Markdown as plain text, at most `n` characters.
pub(super) fn first_line(md: &str, n: usize) -> String {
    let line = md
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .trim_start_matches(['#', '-', '*', '>', ' ']);
    model::shorten(model::plain(line), n)
}

fn thread_row(th: &model::Thread, now: i64, turns: Option<&Vec<ChatLine>>) -> ThreadRow {
    let s = &th.session;
    // Each Slack thread is its own session: name it after its first message.
    let opening = turns
        .and_then(|t| t.iter().find(|x| x.from_user))
        .map(|x| first_line(&x.text, 72))
        .filter(|o| !o.is_empty() && matches!(th.origin, Origin::Slack { .. }));
    let snippet = match turns.and_then(|t| t.last()) {
        Some(last) => format!(
            "{}{}",
            if last.from_user { "you: " } else { "agent: " },
            first_line(&last.text, 160)
        ),
        None => s.name.clone().unwrap_or_else(|| {
            format!("{} messages since {}", s.message_count, s.created_at.get(..10).unwrap_or_default())
        }),
    };
    ThreadRow {
        key: s.key().into(),
        source: th.origin.source(),
        title: opening.unwrap_or_else(|| th.label.clone()),
        snippet,
        place: th.label.clone(),
        when: dates::parse_time(&s.last_activity)
            .map(|t| calendar::ago(now, t))
            .unwrap_or_default(),
        sort: s.last_activity.clone(),
        messages: s.message_count,
        channel: s.channel_id.clone(),
        ..Default::default()
    }
}

fn live_workspace(d: &SpaceData, chats: &Chats, live: &Live, now: i64) -> Workspace {
    let cx = Cx::new(d, chats, now);
    let inbox = model::unfiled(&d.topics, &d.routes, &chats.sessions)
        .iter()
        .map(|th| {
            let row = thread_row(th, now, chats.turns.get(th.session.key()));
            InboxItem {
                key: row.key,
                source: row.source,
                place: th.label.clone(),
                text: row.snippet,
                when: row.when,
                suggestions: Vec::new(),
                channel: row.channel,
            }
        })
        .collect();
    Workspace {
        topics: d.topics.iter().map(|t| live_topic(t, &cx)).collect(),
        key_dates: d.page(model::PLANNING_PAGE).map(|p| model::key_dates(&p.text)).unwrap_or_default(),
        reminders_unavailable: d.reminders_unavailable,
        inbox,
        inbox_title: "Unfiled".into(),
        inbox_note: "Chats no README route files under a topic. Add their chat id to the channel map to file them.".into(),
        host: live.endpoints.zeroclaw.split_once("://").map_or(live.endpoints.zeroclaw.as_str(), |(_, host)| host).into(),
        agent: live.endpoints.agent.clone(),
        today: dates::iso_date(now),
        general_chat: Vec::new(),
        telegram: model::telegram_dm(&chats.sessions, &live.alias()),
        telegram_groups: telegram_groups(d, chats, &live.alias(), now),
        reminder_choices: cx.destinations.choices(),
        reminders: open_reminders(&cx),
    }
}

/// Every open reminder of the space, with the topic it belongs to.
fn open_reminders(cx: &Cx) -> Vec<OpenReminder> {
    let d = cx.data;
    d.reminders
        .iter()
        .zip(&cx.owners)
        .filter(|(r, _)| r.open())
        .map(|(r, owner)| OpenReminder {
            id: r.id.clone(),
            title: r.what.clone(),
            page: r.page.clone(),
            topic: owner.and_then(|id| model::find(&d.topics, id)).map(|t| t.title.clone()),
            deliver_to: cx.delivery(r),
        })
        .collect()
}

/// The Telegram chats the channel map routes to `topic`, each once.
fn telegram_links(routes: &[model::Route], topic: &str) -> Vec<TelegramLink> {
    let mut out: Vec<TelegramLink> = Vec::new();
    for r in routes.iter().filter(|r| r.target == topic && r.telegram()) {
        if !out.iter().any(|l| l.chat_id == r.channel) {
            out.push(TelegramLink { chat_id: r.channel.clone(), label: r.label.clone() });
        }
    }
    out
}

/// The groups `agent`'s bot is in, named as the channel map names them.
fn telegram_groups(d: &SpaceData, chats: &Chats, agent: &str, now: i64) -> Vec<TelegramGroupRow> {
    model::telegram_groups(&chats.sessions, agent)
        .into_iter()
        .map(|g| {
            let routed: Vec<&model::Route> = d.routes.iter().filter(|r| r.channel == g.chat_id).collect();
            TelegramGroupRow {
                label: routed.first().map_or_else(|| model::UNNAMED_GROUP.into(), |r| r.label.clone()),
                snippet: chats.turns.get(&g.key).and_then(|t| t.last()).map(|t| first_line(&t.text, 120)).unwrap_or_default(),
                when: dates::parse_time(&g.last_activity).map(|t| calendar::ago(now, t)).unwrap_or_default(),
                topics: routed.iter().map(|r| r.target.clone()).collect(),
                chat_id: g.chat_id,
            }
        })
        .collect()
}

fn kb(size: u64) -> String {
    if size >= 1024 * 1024 {
        format!("{:.1} MB", size as f64 / 1048576.0)
    } else {
        format!("{} KB", size.div_ceil(1024).max(1))
    }
}
