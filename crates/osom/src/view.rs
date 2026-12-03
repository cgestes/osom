//! What the Osom window shows, built from the space and ZeroClaw into a
//! shared `Workspace` view model.
pub use osom_topics::{KeyDate, Question as QuestionRow, Source, Turn as ChatLine};

pub use margin_ui::{Channel, Hue, Icon};

/// How the design system draws a conversation's source.
pub fn channel(source: Source) -> Channel {
    match source {
        Source::Telegram => Channel::Telegram,
        Source::Slack => Channel::Slack,
        Source::Chat => Channel::Chat,
        Source::Other => Channel::Other,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agenda {
    pub title: String,
    pub repeats: bool,
    /// The chat the pings go to: `Telegram · Car`, `Telegram DM`
    /// (`osom_topics::Destinations`).
    pub deliver_to: String,
    /// Schedule or state: `cron 0 9 14 12 *`, `pending · next ping 2026-11-26`.
    pub detail: String,
    /// `[house]`, or a reminder id.
    pub tag: String,
    /// ISO date used for ordering and for Today.
    pub sort: String,
    pub notes: String,
    /// Shown on Today: false on a topic that only repeats another's entry.
    pub primary: bool,
}

/// A conversation: a Telegram group, a Slack thread, a Margin chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadRow {
    /// Unique ZeroClaw session key.
    pub key: String,
    pub source: Source,
    pub title: String,
    pub snippet: String,
    /// `Home › Car`, `#house`, `Margin chat`.
    pub place: String,
    /// `2 h`, `Yesterday`, `12 Nov`.
    pub when: String,
    /// ISO time for ordering.
    pub sort: String,
    pub messages: u64,
    pub unread: bool,
    /// Turns shown inline when the row is expanded; a row without them opens
    /// its transcript instead.
    pub turns: Vec<(String, String)>,
    /// Its channel (`telegram.home`), when ZeroClaw says.
    pub channel: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocRow {
    /// `PDF`, `MD`, `IMG`.
    pub kind: String,
    pub name: String,
    pub meta: String,
    /// Space path when the document opens in the editor.
    pub path: Option<String>,
}

/// A note of the topic (`<topic>/notes/…`), as its list shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteRow {
    /// Space path: `car/notes/2026-11-30-1432-call-the-garage.md`.
    pub path: String,
    /// Its first line.
    pub title: String,
    /// The line under it.
    pub snippet: String,
    /// When it was written: `30 Nov · 14:32`.
    pub when: String,
    /// What a search looks in, lowercased once: its title, the line under
    /// it and its Markdown (when it was read). Shared, as rows are cloned
    /// with their topic.
    pub search: std::sync::Arc<str>,
}

/// A procedure or a list: Markdown tasks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checklist {
    pub title: String,
    pub meta: String,
    pub items: Vec<(String, bool)>,
    /// Groceries and shopping lists roll up into Today.
    pub shopping: bool,
    /// The page that holds it; a list without one is edited in place.
    pub path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snippet {
    pub file: String,
    pub code: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TopicView {
    /// `house`, `house/hot-water`, `people/alex-sample`.
    pub id: String,
    pub title: String,
    /// Shown above the title: `Osom wife`, `chauffe-eau`.
    pub subtitle: String,
    pub icon: Icon,
    pub hue: Hue,
    /// Sidebar hint: `WOF · 14 Dec`.
    pub next: String,
    pub unread: bool,
    /// Agent-maintained summary; hidden when empty.
    pub brief: String,
    pub brief_by: String,
    /// The topic's own page (README or person page): the Overview shows it
    /// read-only, open to comments; Edit opens it in the editor.
    pub overview_path: Option<String>,
    pub agenda: Vec<Agenda>,
    pub threads: Vec<ThreadRow>,
    pub docs: Vec<DocRow>,
    /// Newest first.
    pub notes: Vec<NoteRow>,
    pub procedures: Vec<Checklist>,
    pub lists: Vec<Checklist>,
    pub questions: Vec<QuestionRow>,
    /// Facts the agent remembers (`memory · topic:<id>`).
    pub facts: Vec<(String, String)>,
    pub code: Vec<Snippet>,
    /// Earlier chat turns in this topic's agent session.
    pub chat: Vec<ChatLine>,
    /// What the context chip says: `Mazda · brief, 4 facts, 2 procedures`.
    pub chat_context: String,
    /// Folder in the space: `topics/house`, `procedures/car`.
    pub vault_path: String,
    /// The Telegram chats routed to this topic.
    pub telegram: Vec<TelegramLink>,
    /// Osom asked the bot for this topic's Telegram group, and the user has
    /// not chosen it yet.
    pub telegram_requested: bool,
    /// Where a folder's reminders go, and the choices its Telegram menu
    /// offers; `None` for a page topic, whose reminders go with its folder.
    pub reminders_to: Option<ReminderChats>,
    pub children: Vec<TopicView>,
}

/// Where a topic's reminders go: Automatic, or the chat its row in the
/// space README's "Reminders → chat" table names (`osom_topics::Destinations`).
/// The chats to choose from are the space's: `Workspace::reminder_choices`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReminderChats {
    /// The chat Automatic gives: its linked chat, a parent's, or the
    /// space's default.
    pub automatic: String,
    /// The chat its own row names (a chat id, or `Telegram DM`); `None` for
    /// Automatic.
    pub chosen: Option<String>,
}

impl TopicView {
    fn find_mut(&mut self, id: &str) -> Option<&mut TopicView> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|c| c.find_mut(id))
    }

    /// This topic, then its sub-topics depth first.
    pub fn all(&self) -> impl Iterator<Item = &TopicView> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let t = stack.pop()?;
            stack.extend(t.children.iter().rev());
            Some(t)
        })
    }

    /// Sources that have discussions here, in order of first appearance.
    pub fn sources(&self) -> Vec<Source> {
        sources_of(&self.threads)
    }

    /// Whether a search for `query` (lowercase) finds it: in its title, the
    /// line under it or its id.
    pub fn matches(&self, query: &str) -> bool {
        [&self.title, &self.subtitle, &self.id].iter().any(|s| s.to_lowercase().contains(query))
    }

    /// Number of nested sub-topics under this topic at any depth.
    pub fn descendant_count(&self) -> usize {
        self.children.iter().map(|c| 1 + c.descendant_count()).sum()
    }

    /// Whether any nested sub-topic under this topic has unread activity.
    pub fn has_unread_descendant(&self) -> bool {
        self.children.iter().any(|c| c.unread || c.has_unread_descendant())
    }
}

/// Ancestor topic IDs for `id`, from outermost to immediate parent.
/// `"a/b/c"` → `["a", "a/b"]`; `"a"` → `[]`.
pub fn topic_ancestors(id: &str) -> impl Iterator<Item = &str> {
    id.match_indices('/').map(|(idx, _)| &id[..idx])
}

/// A turn the hub could not file with confidence.
#[derive(Clone, Debug, PartialEq)]
pub struct InboxItem {
    pub key: String,
    pub source: Source,
    pub place: String,
    pub text: String,
    pub when: String,
    /// (topic id, confidence such as `0.74`); the first is the best guess.
    pub suggestions: Vec<(String, String)>,
    /// Its channel (`telegram.home`), when ZeroClaw says.
    pub channel: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub topics: Vec<TopicView>,
    pub key_dates: Vec<KeyDate>,
    pub reminders_unavailable: bool,
    pub inbox: Vec<InboxItem>,
    /// `Inbox` for turns a classifier would file, `Unfiled` for chats no
    /// route files.
    pub inbox_title: String,
    pub inbox_note: String,
    /// Gateway host and agent for the sidebar footer.
    pub host: String,
    pub agent: String,
    /// ISO date of today, for the agenda.
    pub today: String,
    /// Turns of the general (non-topic) chat.
    pub general_chat: Vec<ChatLine>,
    /// Where the bot can reach the user on Telegram, when it has before.
    pub telegram: Option<osom_topics::TelegramDm>,
    /// The Telegram groups the agent's bot is in, most recent first.
    pub telegram_groups: Vec<TelegramGroupRow>,
    /// The chats a topic's reminders can be sent to.
    pub reminder_choices: Vec<osom_topics::ChatChoice>,
    /// Every open reminder of the space, a topic's or not, in page order.
    pub reminders: Vec<OpenReminder>,
}

/// An open reminder of the space, as the Dashboard checks which job sends it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenReminder {
    pub id: String,
    pub title: String,
    /// The page it is written on: `car/reminders.md`.
    pub page: String,
    /// The title of the topic it belongs to, when one does.
    pub topic: Option<String>,
    /// The chat its pings go to, as its Calendar says it.
    pub deliver_to: String,
}

/// A Telegram chat routed to a topic: a row of the channel map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelegramLink {
    pub chat_id: String,
    pub label: String,
}

/// A Telegram group the agent's bot is in, to link to a topic.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelegramGroupRow {
    pub chat_id: String,
    /// Its name in the channel map, else `Telegram group`.
    pub label: String,
    /// The last thing said there.
    pub snippet: String,
    pub when: String,
    /// Topics it is routed to already.
    pub topics: Vec<String>,
}

/// One row of the sidebar topic tree after applying folded parents.
#[derive(Clone, Copy, Debug)]
pub struct VisibleTopic<'a> {
    pub topic: &'a TopicView,
    pub depth: usize,
    /// `None` for leaf topics, `Some(true)` when expanded, `Some(false)` when folded.
    pub expanded: Option<bool>,
}

impl Workspace {
    pub fn find(&self, id: &str) -> Option<&TopicView> {
        self.all().find(|t| t.id == id)
    }

    /// The topic whose chat with the agent is `session`.
    pub fn find_by_session(&self, session: &str) -> Option<&TopicView> {
        let own = osom_topics::origin(session);
        self.all().find(|t| own == osom_topics::Origin::Topic(osom_topics::topic_slug(&t.id)))
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut TopicView> {
        self.topics.iter_mut().find_map(|t| t.find_mut(id))
    }

    /// Every topic, children after their parent.
    pub fn all(&self) -> impl Iterator<Item = &TopicView> {
        self.topics.iter().flat_map(TopicView::all)
    }

    /// The channel of the conversation `key` (`telegram.home`), when
    /// ZeroClaw says: from a topic's discussions or the Inbox.
    pub fn session_channel(&self, key: &str) -> Option<&str> {
        let threads = self.all().flat_map(|t| &t.threads).map(|t| (&t.key, &t.channel));
        let inbox = self.inbox.iter().map(|i| (&i.key, &i.channel));
        threads.chain(inbox).find(|(k, _)| *k == key).and_then(|(_, channel)| channel.as_deref())
    }

    /// Topics visible in the sidebar tree, skipping descendants of folded topics.
    pub fn visible_topics<'a>(&'a self, is_folded: &impl Fn(&str) -> bool) -> Vec<VisibleTopic<'a>> {
        fn walk<'a>(
            topics: &'a [TopicView],
            depth: usize,
            is_folded: &impl Fn(&str) -> bool,
            out: &mut Vec<VisibleTopic<'a>>,
        ) {
            for topic in topics {
                let expanded = (!topic.children.is_empty()).then(|| !is_folded(&topic.id));
                out.push(VisibleTopic { topic, depth, expanded });
                if expanded == Some(true) {
                    walk(&topic.children, depth + 1, is_folded, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.topics, 0, is_folded, &mut out);
        out
    }
}

/// `n` and the word for it: `1 reminder`, `3 reminders`.
pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The sources of `threads`, in order of first appearance.
pub(crate) fn sources_of(threads: &[ThreadRow]) -> Vec<Source> {
    let mut out = Vec::new();
    for t in threads {
        if !out.contains(&t.source) {
            out.push(t.source);
        }
    }
    out
}
