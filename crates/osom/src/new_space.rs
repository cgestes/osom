//! A new space, step by step. Creating one is rare, so each step makes one
//! decision and says what it means: how the space starts (empty or from
//! Git), its repository, its name and agents, a last check before the
//! gateway creates it, then the optional Telegram bot and Google account,
//! and a summary of what is done and what is left for Space settings.
use super::*;
use crate::space_settings::{BotEntry, ConnectGoogle, TelegramOnboarding, summary};
use hub::names::{self, NameError};
use hub::{CreateSpaceRequest, SpaceInfo, repo_name_from_git_url, slugify_space_id};
use ui::{Choice, StepItem, StepState, Steps, Wizard};

/// The Spaces dialog's panel while the wizard runs: one height for every
/// step, so Next and Back stay where they were.
pub(super) const WIZARD_SIZING: &str = "max-w-[740px] max-h-full sm:h-[88vh] sm:max-h-[720px]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Start,
    Repository,
    Name,
    Create,
    Telegram,
    Google,
    Done,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Repository => "Repository",
            Self::Name => "Name",
            Self::Create => "Create",
            Self::Telegram => "Telegram",
            Self::Google => "Google",
            Self::Done => "Done",
        }
    }

    /// The steps of a new space: a repository to clone comes before its name.
    fn all(import: bool) -> Vec<Step> {
        let mut steps = vec![Self::Start];
        if import {
            steps.push(Self::Repository);
        }
        steps.extend([Self::Name, Self::Create, Self::Telegram, Self::Google, Self::Done]);
        steps
    }

    /// Whether the step comes once the gateway has the space.
    fn after_create(self) -> bool {
        matches!(self, Self::Telegram | Self::Google | Self::Done)
    }

    /// The step after this one.
    fn next(self, import: bool) -> Option<Step> {
        let steps = Self::all(import);
        steps.get(steps.iter().position(|s| *s == self)? + 1).copied()
    }

    /// The step before this one. The gateway has the space once it's
    /// created: there is no going back before that.
    fn back(self, import: bool) -> Option<Step> {
        let steps = Self::all(import);
        let before = *steps.get(steps.iter().position(|s| *s == self)?.checked_sub(1)?)?;
        (before.after_create() == self.after_create()).then_some(before)
    }
}

/// How an optional connection ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Outcome {
    #[default]
    Open,
    Connected,
    Later,
}

/// What the person chose so far, before the gateway creates the space.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    import: bool,
    git_url: String,
    branch: String,
    title: String,
    id: String,
    agent: String,
    review: String,
}

/// The wizard's fields, one signal each, for the `Field`s that edit them.
#[derive(Clone, Copy)]
struct Fields {
    import: Signal<bool>,
    git_url: Signal<String>,
    branch: Signal<String>,
    title: Signal<String>,
    id: Signal<String>,
    agent: Signal<String>,
    review: Signal<String>,
}

impl Fields {
    fn new() -> Self {
        Self {
            import: Signal::new(false),
            git_url: Signal::new(String::new()),
            branch: Signal::new(String::new()),
            title: Signal::new(String::new()),
            id: Signal::new(String::new()),
            agent: Signal::new(String::new()),
            review: Signal::new(String::new()),
        }
    }

    /// The draft, with the start read by `choice` and each text by `text`.
    fn draft(self, choice: impl Fn(Signal<bool>) -> bool, text: impl Fn(Signal<String>) -> String) -> Draft {
        Draft {
            import: choice(self.import),
            git_url: text(self.git_url),
            branch: text(self.branch),
            title: text(self.title),
            id: text(self.id),
            agent: text(self.agent),
            review: text(self.review),
        }
    }

    /// The draft now, for a handler: changes to it don't render again.
    fn peek(self) -> Draft {
        self.draft(|s| *s.peek(), |s| s.peek().clone())
    }

    /// The draft, rendering again as it changes.
    fn get(self) -> Draft {
        self.draft(|s| s(), |s| s())
    }
}

fn given(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

impl Draft {
    /// The repository's name, the default name of an imported space.
    fn repo(&self) -> String {
        if self.import { repo_name_from_git_url(&self.git_url) } else { String::new() }
    }

    fn title(&self) -> String {
        given(&self.title).unwrap_or_else(|| self.repo())
    }

    fn id(&self) -> String {
        given(&self.id).unwrap_or_else(|| slugify_space_id(&self.title()))
    }

    /// The agent the gateway gives the space unless one is chosen.
    fn agent(&self) -> String {
        given(&self.agent).unwrap_or_else(|| names::agent_alias(&self.id()))
    }

    fn review(&self) -> String {
        given(&self.review).unwrap_or_else(|| names::review_alias(&self.id()))
    }

    /// Why Next can't leave `step` yet. `spaces` are the gateway's spaces,
    /// archived ones included. The names follow the gateway's rules
    /// (`names`), which it checks again when it creates the space.
    fn problem(&self, step: Step, spaces: &[SpaceInfo]) -> Option<String> {
        match step {
            Step::Repository => {
                let url = self.git_url.trim();
                if url.is_empty() {
                    Some("Enter the repository’s address.".into())
                } else if url.chars().any(char::is_whitespace) || self.repo().is_empty() {
                    Some("Use an address like git@github.com:you/notes.git or https://github.com/you/notes.".into())
                } else {
                    None
                }
            }
            Step::Name => {
                let id = self.id();
                if self.title().trim().is_empty() && id.is_empty() {
                    return Some("Give the space a name.".into());
                }
                if id.is_empty() {
                    return Some("Use letters or digits in the name, or choose an id below.".into());
                }
                match names::check_id(&id) {
                    Ok(()) => {}
                    Err(NameError::Reserved) => return Some("“default” is reserved. Choose another id.".into()),
                    Err(_) => {
                        return Some("An id uses lowercase letters, digits, - and _, and starts with a letter or a digit.".into());
                    }
                }
                let known = |found: Option<names::SpaceNames>| found.and_then(|n| spaces.iter().find(|s| s.id == n.id));
                if let Some(other) = known(names::space_with_id(&id, spaces.iter().map(SpaceInfo::names))) {
                    return Some(if other.enabled {
                        format!("{} already uses the id {id}. Choose another name or id.", other.display_title())
                    } else {
                        format!("The archived space {} uses the id {id}. Restore it from Archived spaces, or choose another name or id.", other.display_title())
                    });
                }
                // The gateway creates both agents for this space alone: an
                // agent of another space would work in its folder, or read it.
                for (who, alias, instead) in [("An agent", self.agent(), "id or agent"), ("A review agent", self.review(), "review agent")] {
                    match names::check_agent(&alias, true) {
                        Ok(()) => {}
                        Err(NameError::Reserved) => return Some(format!("“default” is ZeroClaw’s own agent. Choose another {instead}.")),
                        Err(_) => {
                            let like = names::agent_alias(&alias);
                            return Some(if names::check_agent(&like, true).is_ok() {
                                format!("{who}’s name uses lowercase letters, digits and single underscores, like @{like}.")
                            } else {
                                format!("{who}’s name uses lowercase letters, digits and single underscores.")
                            });
                        }
                    }
                    if let Some(other) = known(names::space_with_agent(&alias, spaces.iter().map(SpaceInfo::names))) {
                        return Some(format!("@{alias} already belongs to {}. Choose another {instead}.", other.display_title()));
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn request(&self) -> CreateSpaceRequest {
        CreateSpaceRequest {
            id: self.id(),
            title: given(&self.title()),
            agent: given(&self.agent),
            review_agent: given(&self.review),
            path: None,
            git_url: self.import.then(|| given(&self.git_url)).flatten(),
            branch: self.import.then(|| given(&self.branch)).flatten(),
        }
    }
}

/// A fact about the space: its name, what it is, and what that means.
#[component]
fn Fact(name: &'static str, value: String, #[props(default)] note: Option<String>) -> Element {
    rsx! {
        div { class: "ui-row flex flex-wrap items-baseline gap-x-3 gap-y-0.5 py-2 border-0 border-t border-solid border-line first:border-t-0 first:pt-0",
            span { class: "w-28 flex-none type-hint text-muted", "{name}" }
            span { class: "min-w-0 flex-1 flex flex-col gap-0.5",
                code { class: "font-mono text-body text-ink break-all", "{value}" }
                if let Some(note) = note { span { class: "type-hint text-faint", "{note}" } }
            }
        }
    }
}

/// A paragraph of guidance, beside a mark.
#[component]
fn Point(icon: Icon, hue: Hue, title: &'static str, text: &'static str) -> Element {
    rsx! {
        div { class: "flex items-start gap-3",
            Tile { icon, hue }
            div { class: "min-w-0 flex flex-col gap-0.5",
                span { class: "type-control text-ink", "{title}" }
                span { class: "type-hint text-muted", "{text}" }
            }
        }
    }
}

/// The new-space wizard, inside the Spaces dialog. `spaces` are the
/// gateway's spaces (to refuse an id that is taken); `oncreated` runs once
/// the gateway has the space, `onleave` when it is cancelled before that,
/// `onsettings` to finish in Space settings and `ondone` to open it.
#[component]
pub(super) fn NewSpace(
    gateway: Signal<Option<Live>>,
    spaces: Signal<Vec<SpaceInfo>>,
    mut busy: Signal<bool>,
    oncreated: EventHandler<SpaceInfo>,
    onleave: EventHandler<()>,
    onsettings: EventHandler<SpaceInfo>,
    ondone: EventHandler<SpaceInfo>,
) -> Element {
    let mut step = use_signal(|| Step::Start);
    let fields = use_hook(Fields::new);
    let Fields { mut import, git_url, branch, title, id: custom_id, agent: custom_agent, review: custom_review } = fields;
    let mut own_ids = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut created = use_signal(|| None::<SpaceInfo>);
    let mut telegram = use_signal(Outcome::default);
    let mut google = use_signal(Outcome::default);
    let mut google_account = use_signal(|| None::<String>);
    let mut bot_setup = use_signal(|| false);

    let draft = fields.get();
    let paired = gateway.read().as_ref().is_some_and(Live::paired);
    let current = step();
    let steps = Step::all(draft.import);
    let at = steps.iter().position(|s| *s == current).unwrap_or(0);
    let problem = draft.problem(current, &spaces.read());

    let go = use_callback(move |to: Step| {
        error.set(None);
        step.set(to);
    });
    let create = use_callback(move |()| {
        if *busy.peek() || created.peek().is_some() {
            return;
        }
        let draft = fields.peek();
        if draft.problem(Step::Name, &spaces.peek()).is_some() {
            go.call(Step::Name);
            return;
        }
        let Some(live) = gateway.peek().clone().filter(Live::paired) else {
            error.set(Some("Pair this device with the gateway first.".into()));
            return;
        };
        let request = draft.request();
        busy.set(true);
        error.set(None);
        spawn(async move {
            let result = live.zc.create_space(&request).await;
            busy.set(false);
            match result {
                Ok(space) => {
                    created.set(Some(space.clone()));
                    go.call(Step::Telegram);
                    oncreated.call(space);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    });
    let next = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let draft = fields.peek();
        let here = *step.peek();
        if draft.problem(here, &spaces.peek()).is_some() {
            return;
        }
        match here {
            Step::Create => create.call(()),
            _ => {
                if let Some(to) = here.next(draft.import) {
                    go.call(to);
                }
            }
        }
    });
    let back = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let to = step.peek().back(*import.peek());
        if let Some(to) = to {
            go.call(to);
        }
    });
    // Leave the connections for later: straight to the summary.
    let finish_later = use_callback(move |()| {
        if *telegram.peek() == Outcome::Open {
            telegram.set(Outcome::Later);
        }
        if *google.peek() == Outcome::Open {
            google.set(Outcome::Later);
        }
        go.call(Step::Done);
    });
    let escape = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        match (*step.peek(), created.peek().clone()) {
            (_, None) => onleave.call(()),
            (Step::Done, Some(space)) => ondone.call(space),
            (_, Some(_)) => finish_later.call(()),
        }
    });

    let items: Vec<StepItem> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let outcome = match s {
                Step::Telegram => telegram(),
                Step::Google => google(),
                _ => Outcome::Connected,
            };
            let state = if i == at {
                StepState::Current
            } else if i > at {
                StepState::Todo
            } else if outcome == Outcome::Later {
                StepState::Skipped
            } else {
                StepState::Done
            };
            StepItem::new(s.label(), state)
        })
        .collect();

    let space = created();
    if bot_setup() && let Some(space) = space.clone() {
        return rsx! {
            div { id: "new-space", class: "min-h-0 flex-auto flex flex-col",
                div { class: "flex-none px-4 sm:px-5 py-3 border-0 border-b border-solid border-line bg-surface",
                    Steps { label: "New space steps", items }
                }
                TelegramOnboarding { gateway, space, busy, entry: BotEntry::New,
                    onconnected: move |_| telegram.set(Outcome::Connected),
                    onclose: move |_| {
                        bot_setup.set(false);
                        if *telegram.peek() == Outcome::Connected {
                            go.call(Step::Google);
                        }
                    },
                }
            }
        };
    }

    let name = space.as_ref().map(|s| s.display_title().to_owned()).unwrap_or_else(|| draft.title());
    let next_button = || rsx! {
        Button { id: "new-space-next", label: "Next", text: "Next", icon: Icon::Arrow, class: "flex-row-reverse",
            variant: Variant::Primary, disabled: busy() || problem.is_some(), onclick: move |_| next.call(()) }
    };
    let later_button = |what: &'static str| rsx! {
        Button { id: "new-space-later", label: format!("Set up {what} later"), text: "Later", disabled: busy(),
            onclick: move |_| {
                match *step.peek() {
                    Step::Telegram => telegram.set(Outcome::Later),
                    _ => google.set(Outcome::Later),
                }
                next.call(());
            } }
    };
    let (heading, intro, body, actions): (String, String, Element, Element) = match current {
        Step::Start => (
            "Create a space".into(),
            "A space keeps one part of your life apart from the rest: its notes, its agent and its connections.".into(),
            rsx! {
                if !paired {
                    Banner { text: if cfg!(target_arch = "wasm32") {
                            "Pair this browser with the gateway before you create the space."
                        } else {
                            "Pair this device with the gateway before you create the space."
                        }, tone: Tone::Warn }
                }
                Card { id: "new-space-about", class: "flex flex-col gap-3",
                    CardTitle { text: "What a space has" }
                    Point { icon: Icon::Folder, hue: Hue::Ochre, title: "Its own folder",
                        text: "A git repository on your gateway, with a copy on each device so you can read and edit offline. Its topics are folders." }
                    Point { icon: Icon::Sparkle, hue: Hue::Pine, title: "Its own agents",
                        text: "An agent that reads and writes only this space, and a review agent that answers comments on its pages without changing them." }
                    Point { icon: Icon::Link, hue: Hue::Plum, title: "Its own connections",
                        text: "A Telegram bot and a Google account, if you want them. Other spaces can’t use them." }
                }
                div { role: "radiogroup", aria_label: "How the space starts", class: "flex flex-col gap-2",
                    span { class: "type-control text-ink", "How should it start?" }
                    Choice { id: "new-space-empty", label: "Start empty", icon: Icon::Plus, selected: !draft.import,
                        hint: "Osom sets up a new folder with a README. Most spaces start here.".to_string(),
                        onclick: move |_| import.set(false) }
                    Choice { id: "new-space-git", label: "Import from Git", icon: Icon::ArrowDown, selected: draft.import,
                        hint: "Clone a repository of Markdown notes you already keep. The gateway uses its own SSH keys or git credentials.".to_string(),
                        onclick: move |_| import.set(true) }
                }
            },
            next_button(),
        ),
        Step::Repository => (
            "Choose the repository".into(),
            "The gateway clones it once. From then on the space lives on the gateway like any other.".into(),
            rsx! {
                div { class: "flex flex-col gap-1.5",
                    label { r#for: "new-space-git-url", class: "type-control text-ink", "Repository address" }
                    Field { id: "new-space-git-url", value: git_url, mono: true, placeholder: "git@github.com:you/notes.git",
                        onenter: next, onescape: escape }
                    if let Some(problem) = problem.clone().filter(|_| !draft.git_url.trim().is_empty()) {
                        div { id: "new-space-problem", role: "status", class: "type-hint text-alert", "{problem}" }
                    } else {
                        div { class: "type-hint text-muted", "SSH (git@…) or HTTPS. A private repository must be readable with the gateway’s own keys or credentials." }
                    }
                }
                div { class: "flex flex-col gap-1.5",
                    label { r#for: "new-space-branch", class: "type-control text-ink", "Branch (optional)" }
                    Field { id: "new-space-branch", value: branch, mono: true, placeholder: "The repository’s default branch",
                        onenter: next, onescape: escape }
                }
            },
            next_button(),
        ),
        Step::Name => (
            "Name the space".into(),
            "The name shows in the space switcher. You can rename the space later; its id and agents stay.".into(),
            rsx! {
                div { class: "flex flex-col gap-1.5",
                    label { r#for: "new-space-title", class: "type-control text-ink", "Space name" }
                    Field { id: "new-space-title", value: title,
                        placeholder: if draft.repo().is_empty() { "Family, Climbing, Project A".to_string() } else { draft.repo() },
                        onenter: next, onescape: escape }
                    if let Some(problem) = problem.clone().filter(|_| !draft.title.trim().is_empty() || own_ids()) {
                        div { id: "new-space-problem", role: "status", class: "type-hint text-alert", "{problem}" }
                    }
                }
                Card { id: "new-space-preview",
                    Fact { name: "Space ID", value: if draft.id().is_empty() { "–".to_string() } else { draft.id() },
                        note: "In links to its pages and on the gateway. It can’t change." }
                    Fact { name: "Agent", value: format!("@{}", draft.agent()),
                        note: "Reads and writes this space. Osom adds it to ZeroClaw." }
                    Fact { name: "Review agent", value: format!("@{}", draft.review()),
                        note: "Answers comments on its pages, read-only." }
                }
                div { class: "flex flex-col",
                    Disclosure { id: "new-space-own-ids", label: "Choose the id and agents yourself", expanded: own_ids(),
                        controls: "new-space-ids", ontoggle: move |_| own_ids.toggle() }
                    div { id: "new-space-ids", class: if own_ids() { "pt-2 grid grid-cols-3 max-sm:grid-cols-1 gap-3" },
                        if own_ids() {
                            for (field, label, value, placeholder) in [
                                ("new-space-id", "Space ID", custom_id, draft.id()),
                                ("new-space-agent", "Agent", custom_agent, draft.agent()),
                                ("new-space-review", "Review agent", custom_review, draft.review()),
                            ] {
                                div { key: "{field}", class: "min-w-0 flex flex-col gap-1.5",
                                    label { r#for: field, class: "type-hint text-muted", "{label}" }
                                    Field { id: field, value, mono: true, placeholder, onenter: next, onescape: escape }
                                }
                            }
                        }
                    }
                }
            },
            next_button(),
        ),
        Step::Create => (
            format!("{} {name}", if draft.import { "Import" } else { "Create" }),
            "Check what the gateway will set up. Connections come next, and both are optional.".into(),
            rsx! {
                if !paired {
                    Banner { text: if cfg!(target_arch = "wasm32") {
                            "Pair this browser with the gateway to create the space: choose Pair in Chat, or Connection… in the status menu."
                        } else {
                            "Pair this device with the gateway to create the space: choose Connection… in the status menu."
                        }, tone: Tone::Warn }
                }
                Card { id: "new-space-summary",
                    Fact { name: "Name", value: name.clone() }
                    Fact { name: "Space ID", value: draft.id() }
                    Fact { name: "Folder", value: if draft.import {
                            match given(&draft.branch) {
                                Some(b) => format!("{} · {b}", draft.git_url.trim()),
                                None => draft.git_url.trim().to_owned(),
                            }
                        } else { "A new git repository".into() },
                        note: if draft.import { "Cloned by the gateway. A large repository takes a few minutes." } else { "With a README to start from." } }
                    Fact { name: "Agents", value: format!("@{} · @{}", draft.agent(), draft.review()) }
                }
                if let Some(message) = error() {
                    Banner { id: "new-space-error", text: message, tone: Tone::Alert }
                }
            },
            rsx! {
                Button { id: "new-space-create", label: if draft.import { "Import space" } else { "Create space" },
                    text: match (busy(), draft.import) {
                        (true, true) => "Importing…",
                        (true, false) => "Creating…",
                        (false, true) => "Import space",
                        (false, false) => "Create space",
                    },
                    icon: Icon::Plus, variant: Variant::Primary, disabled: busy() || !paired || problem.is_some(),
                    onclick: move |_| create.call(()) }
            },
        ),
        Step::Telegram => {
            let agent = space.as_ref().map(|s| s.agent.clone()).unwrap_or_default();
            (
                "Chat from Telegram".into(),
                format!("Optional. Talk with @{agent} from Telegram, on your phone or anywhere else."),
                rsx! {
                    if telegram() == Outcome::Connected {
                        Banner { id: "new-space-telegram-done", text: "The Telegram bot is connected.", tone: Tone::Info }
                    } else {
                        Banner { text: format!("{name} is created. Its agents are ready in ZeroClaw."), tone: Tone::Neutral }
                        Card { id: "new-space-telegram", class: "flex flex-col gap-3",
                            CardTitle { text: "How it works", icon: Icon::Telegram, note: "About two minutes".to_string() }
                            ol { class: "m-0 p-0 list-none flex flex-col gap-2.5",
                                for (i, text) in [
                                    "Create a bot with @BotFather in Telegram. Osom suggests its name.",
                                    "Paste the token BotFather sends you. Osom checks it with Telegram.",
                                    "Tap Start in Telegram. The bot then answers from this space.",
                                ].into_iter().enumerate() {
                                    li { key: "{i}", class: "flex items-start gap-2.5",
                                        Badge { text: (i + 1).to_string(), tone: Tone::Accent }
                                        span { class: "type-ui text-muted", "{text}" }
                                    }
                                }
                            }
                            span { class: "type-hint text-faint", "You need Telegram on this device or on your phone. You can let other people chat with the bot later." }
                        }
                    }
                },
                if telegram() == Outcome::Connected {
                    next_button()
                } else {
                    rsx! {
                        {later_button("the Telegram bot")}
                        Button { id: "new-space-bot", label: "Set up the Telegram bot", text: "Set up bot", icon: Icon::Telegram,
                            variant: Variant::Primary, disabled: busy(), onclick: move |_| bot_setup.set(true) }
                    }
                },
            )
        }
        Step::Google => (
            "Connect Google".into(),
            "Optional. Let the agent search and read your Drive, Gmail, Docs and Sheets, and, if you allow it, make changes.".into(),
            match space.clone() {
                Some(space) => rsx! {
                    ConnectGoogle { gateway, space, busy, onescape: escape,
                        onconnected: move |email| {
                            google.set(Outcome::Connected);
                            google_account.set(Some(email));
                        } }
                    span { class: "type-hint text-faint", "You sign in on Google’s own page. The gateway keeps the grant for this space only, and you can change or remove it in Space settings." }
                },
                None => rsx! {},
            },
            if google() == Outcome::Connected { next_button() } else { later_button("Google") },
        ),
        Step::Done => (
            format!("{name} is ready"),
            "Here is what is set up. Anything left waits in Space settings.".into(),
            match space.clone() {
                Some(space) => rsx! { Summary { gateway, space, telegram: telegram(), google_account: google_account(), onsettings } },
                None => rsx! {},
            },
            match space.clone() {
                Some(space) => rsx! {
                    Button { id: "new-space-open", label: format!("Open {name}"), text: format!("Open {name}"), icon: Icon::Arrow, class: "flex-row-reverse",
                        variant: Variant::Primary, onclick: move |_| ondone.call(space.clone()) }
                },
                None => rsx! {},
            },
        ),
    };
    let action = if space.is_none() {
        rsx! { Button { id: "new-space-cancel", label: "Cancel the new space", text: "Cancel", variant: Variant::Ghost,
            disabled: busy(), onclick: move |_| onleave.call(()) } }
    } else if current != Step::Done {
        rsx! { Button { id: "new-space-finish-later", label: "Finish the connections later", text: "Finish later", variant: Variant::Ghost,
            disabled: busy(), onclick: move |_| finish_later.call(()) } }
    } else {
        rsx! {}
    };
    let can_go_back = current.back(draft.import).is_some();
    rsx! {
        div { id: "new-space", tabindex: "-1", class: "min-h-0 flex-auto flex flex-col outline-none",
            onkeydown: move |e| if e.key() == Key::Named(NamedKey::Escape) { e.stop_propagation(); escape.call(()); },
            Wizard { id: "new-space-wizard", title_id: SPACE_DIALOG_TITLE.to_string(),
                crumb: format!("New space · Step {} of {}", at + 1, steps.len()),
                title: heading, intro, steps: items, action,
                onback: can_go_back.then_some(back), back_disabled: busy(),
                actions,
                {body}
            }
        }
    }
}

/// What the new space has once the wizard ends, and where to finish the
/// rest. Asks the gateway, and falls back on what the wizard saw.
#[component]
fn Summary(
    gateway: Signal<Option<Live>>,
    space: SpaceInfo,
    telegram: Outcome,
    /// The Google account connected in the wizard, if one was.
    google_account: Option<String>,
    onsettings: EventHandler<SpaceInfo>,
) -> Element {
    let id = space.id.clone();
    let status = use_resource(move || {
        let live = gateway();
        let id = id.clone();
        async move { live?.zc.space_connections(&id).await.ok() }
    });
    let (bot, account) = match &*status.read() {
        Some(Some(c)) => (
            c.telegram.iter().find(|b| b.enabled).map(|b| b.display_name()),
            c.google.as_ref().filter(|_| !c.google_detached).map(|a| format!("{} · {}", a.email, summary(a.access))),
        ),
        _ => (
            (telegram == Outcome::Connected).then(|| "Connected".to_string()),
            google_account,
        ),
    };
    let left = bot.is_none() || account.is_none();
    let agents = format!("{} · @{} · @{}", space.id, space.agent, space.review_agent_or("scribe"));
    let state = |done: bool| if done { "Done".to_string() } else { "Later".to_string() };
    let settings = space.clone();
    rsx! {
        Card { id: "new-space-done",
            Rows {
                Row { title: "Space and agents", leading: rsx! { Tile { icon: Icon::Folder, hue: Hue::Ochre } },
                    sub: rsx! { SubItem { text: agents } }, trailing: state(true) }
                Row { title: "Telegram bot", leading: rsx! { Tile { icon: Icon::Telegram, hue: Hue::Slate } },
                    sub: rsx! { SubItem { text: bot.clone().unwrap_or_else(|| "Not set up · Add bot".into()) } }, trailing: state(bot.is_some()) }
                Row { title: "Google", leading: rsx! { Tile { icon: Icon::Link, hue: Hue::Plum } },
                    sub: rsx! { SubItem { text: account.clone().unwrap_or_else(|| "Not connected · Google Workspace".into()) } }, trailing: state(account.is_some()) }
            }
        }
        if left {
            div { class: "flex flex-wrap items-center gap-x-3 gap-y-2",
                span { class: "min-w-0 flex-1 type-ui text-muted",
                    "To finish later, open Spaces and choose Edit beside {space.display_title()}."
                }
                Button { id: "new-space-settings", label: "Open Space settings", text: "Space settings", icon: Icon::Sliders,
                    onclick: move |_| onsettings.call(settings.clone()) }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use dioxus_native::DioxusDocument;
    use margin_editor::testing::{attribute, commit_text, has, open, press, render, select, settle, tap, text, value};
    use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn space(id: &str, agent: &str, enabled: bool) -> SpaceInfo {
        SpaceInfo { id: id.into(), title: id.to_uppercase(), agent: agent.into(), enabled, ..Default::default() }
    }

    /// What the gateway was asked, and what the wizard handed back.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl PartialEq for Log {
        fn eq(&self, other: &Self) -> bool {
            Arc::ptr_eq(&self.0, &other.0)
        }
    }

    impl Log {
        fn push(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }
        fn has(&self, needle: &str) -> bool {
            self.0.lock().unwrap().iter().any(|line| line.contains(needle))
        }
    }

    /// A gateway that creates the space `family` and reports it has no
    /// connections yet, with a Google client of its own.
    struct Gateway {
        url: String,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Gateway {
        fn start(log: Log) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            let thread = std::thread::spawn(move || {
                while !stopped.load(Ordering::Relaxed) {
                    let stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                        Err(e) => panic!("{e}"),
                    };
                    stream.set_nonblocking(false).unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    let mut length = 0;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line.trim().is_empty() {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':')
                            && name.eq_ignore_ascii_case("content-length")
                        {
                            length = value.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let mut words = request.split_whitespace();
                    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                    log.push(format!("{method} {target} {}", String::from_utf8_lossy(&body)));
                    let (status, reply) = match (method, target) {
                        ("POST", "/api/spaces") => (
                            "201 Created",
                            r#"{"id":"family","agent":"family","review_agent":"scribe_family","title":"Family","enabled":true}"#,
                        ),
                        ("GET", "/api/spaces/family/connections") => (
                            "200 OK",
                            r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#,
                        ),
                        _ => ("404 Not Found", r#"{"error":"not here"}"#),
                    };
                    let mut stream = &stream;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                }
            });
            Self { url, stop, thread: Some(thread) }
        }
    }

    impl Drop for Gateway {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// The wizard in the Spaces dialog's frame, paired with `url`.
    #[component]
    fn Host(url: String, spaces: Vec<SpaceInfo>, log: Log) -> Element {
        let gateway = use_signal(|| {
            (!url.is_empty()).then(|| Live {
                endpoints: hub::Endpoints::new("", &url, ""),
                space: None,
                zc: Arc::new(hub::ZeroClaw::new(&url, Some("test-token".into()))),
            })
        });
        let spaces = use_signal(|| spaces.clone());
        let busy = use_signal(|| false);
        let (created, left, settings, opened) = (log.clone(), log.clone(), log.clone(), log.clone());
        rsx! {
            style { {ui::CSS} }
            DialogFrame { id: "test-dialog", label: "New space", labelledby: "space-dialog-title", inset: "p-2 sm:p-5",
                sizing: WIZARD_SIZING, onclose: |_| {},
                NewSpace { gateway, spaces, busy,
                    oncreated: move |s: SpaceInfo| created.push(format!("created {}", s.id)),
                    onleave: move |_| left.push("left".into()),
                    onsettings: move |s: SpaceInfo| settings.push(format!("settings {}", s.id)),
                    ondone: move |s: SpaceInfo| opened.push(format!("opened {}", s.id)),
                }
            }
        }
    }

    fn wizard(url: &str, spaces: Vec<SpaceInfo>, log: &Log) -> DioxusDocument {
        open(VirtualDom::new_with_props(Host, HostProps { url: url.into(), spaces, log: log.clone() }))
    }

    fn disabled(doc: &DioxusDocument, id: &str) -> bool {
        attribute(doc, id, "disabled").is_some()
    }

    fn step_state(doc: &DioxusDocument, label: &str) -> bool {
        let dom = doc.inner.borrow();
        dom.query_selector(&format!("li[aria-label=\"{label}\"]")).unwrap().is_some()
    }

    #[test]
    fn the_wizard_creates_the_space_then_offers_each_connection_and_sums_up() {
        let log = Log::default();
        let gateway = Gateway::start(log.clone());
        let mut doc = wizard(&gateway.url, vec![space("work", "work", true)], &log);

        let start = text(&doc, "new-space-wizard");
        assert!(start.contains("Step 1 of 6") && start.contains("Its own agents"), "{start}");
        assert!(!start.contains("Pair this"), "this device is paired");
        assert_eq!(attribute(&doc, "new-space-empty", "aria-checked").as_deref(), Some("true"), "a space starts empty unless asked");
        tap(&mut doc, "new-space-next");

        // Next waits for a name whose id is free.
        assert!(text(&doc, "new-space-wizard").contains("Name the space"));
        assert!(disabled(&doc, "new-space-next"));
        tap(&mut doc, "new-space-title");
        commit_text(&mut doc, "Work");
        assert!(text(&doc, "new-space-problem").contains("WORK already uses the id work"));
        assert!(disabled(&doc, "new-space-next"));
        select(&doc, "new-space-title", [0, 4]);
        commit_text(&mut doc, "Family");
        assert!(!has(&doc, "new-space-problem") && !disabled(&doc, "new-space-next"));
        let preview = text(&doc, "new-space-preview");
        assert!(preview.contains("family") && preview.contains("@family") && preview.contains("@scribe_family"), "{preview}");
        tap(&mut doc, "new-space-next");

        // Back keeps what was typed.
        assert!(text(&doc, "new-space-summary").contains("A new git repository"));
        tap(&mut doc, "new-space-wizard-back");
        assert_eq!(value(&doc, "new-space-title"), "Family");
        tap(&mut doc, "new-space-next");
        assert!(step_state(&doc, "Start: done") && step_state(&doc, "Create: current") && step_state(&doc, "Telegram: to do"));

        tap(&mut doc, "new-space-create");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "new-space-bot"));
        render(&mut doc);
        assert!(log.has("created family"), "the window switches to it");
        assert!(log.has(r#"POST /api/spaces {"id":"family","title":"Family"}"#), "the gateway picks the agents");
        assert!(!has(&doc, "new-space-wizard-back"), "no way back to before the space existed");
        assert!(text(&doc, "new-space-wizard").contains("Step 4 of 6"));

        // The bot guide opens in the wizard; Cancel comes back to the step.
        tap(&mut doc, "new-space-bot");
        assert!(has(&doc, "telegram-onboarding") && has(&doc, "telegram-have-token"));
        assert!(!has(&doc, "new-space-wizard") && step_state(&doc, "Telegram: current"), "the steps stay in view");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "telegram-onboarding") && has(&doc, "new-space-bot"));
        tap(&mut doc, "new-space-later");

        // Google: what the agent may use, ticked here; editing includes reading.
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
        render(&mut doc);
        assert!(step_state(&doc, "Telegram: left for later"));
        let checked = |doc: &DioxusDocument, id: &str| attribute(doc, id, "aria-checked").as_deref() == Some("true");
        for service in ["Drive", "Gmail", "Docs", "Sheets"] {
            assert!(!checked(&doc, &format!("space-read-{service}")), "{service} starts off");
        }
        assert!(disabled(&doc, "new-space-google-start"), "nothing to ask Google for yet");
        tap(&mut doc, "space-write-Docs");
        assert!(checked(&doc, "space-write-Docs") && checked(&doc, "space-read-Docs"), "editing Docs includes reading them");
        assert!(!has(&doc, "space-write-Gmail"), "Gmail stays read-only");
        assert!(!disabled(&doc, "new-space-google-start"), "the gateway has a Google client");
        tap(&mut doc, "new-space-later");

        // The summary says what is left, and where to finish it.
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "new-space-done") && text(doc, "new-space-done").contains("Not set up"));
        let done = text(&doc, "new-space-done");
        assert!(done.contains("family · @family · @scribe_family") && done.contains("Not connected") && done.contains("Later"), "{done}");
        assert!(text(&doc, "new-space-wizard").contains("Family is ready"));
        tap(&mut doc, "new-space-settings");
        assert!(log.has("settings family"));
        tap(&mut doc, "new-space-open");
        assert!(log.has("opened family"));
    }

    #[test]
    fn an_import_asks_for_its_repository_and_is_named_after_it() {
        let log = Log::default();
        let mut doc = wizard("", Vec::new(), &log);
        assert!(text(&doc, "new-space-wizard").contains("Pair this device"));
        tap(&mut doc, "new-space-git");
        assert_eq!(attribute(&doc, "new-space-git", "aria-checked").as_deref(), Some("true"));
        assert!(text(&doc, "new-space-wizard").contains("Step 1 of 7"));
        tap(&mut doc, "new-space-next");
        assert!(text(&doc, "new-space-wizard").contains("Choose the repository"));
        assert!(disabled(&doc, "new-space-next"));
        tap(&mut doc, "new-space-git-url");
        commit_text(&mut doc, "notes");
        assert!(text(&doc, "new-space-problem").contains("git@github.com"));
        select(&doc, "new-space-git-url", [0, 5]);
        commit_text(&mut doc, "git@github.com:me/climbing-notes.git");
        tap(&mut doc, "new-space-next");

        // The repository's name is the default: Next needs nothing typed.
        assert!(!disabled(&doc, "new-space-next"));
        assert!(text(&doc, "new-space-preview").contains("@climbing_notes"));
        tap(&mut doc, "new-space-next");
        let summary = text(&doc, "new-space-summary");
        assert!(summary.contains("git@github.com:me/climbing-notes.git") && summary.contains("climbing-notes"), "{summary}");
        assert!(text(&doc, "new-space-create").contains("Import space"));
        assert!(disabled(&doc, "new-space-create"), "not paired");

        // Escape, like Cancel, leaves before anything is created.
        tap(&mut doc, "new-space-wizard-back");
        let focused = doc.inner.borrow().get_focussed_node_id();
        assert_eq!(focused, Some(margin_editor::testing::id(&doc, "space-dialog-title")), "each step's title takes the focus");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(log.has("left"));
    }

    /// Paint each step to `target/topics-shots/new-space-*.png`, on a Mac's
    /// window and on a phone. `cargo test -p osom new_space_shots -- --ignored`
    #[test]
    #[ignore = "writes screenshots"]
    fn new_space_shots() {
        use blitz_traits::shell::Viewport;
        let dir =std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("target/topics-shots");
        std::fs::create_dir_all(&dir).unwrap();
        let paint = |doc: &mut DioxusDocument, (w, h): (u32, u32), name: &str| {
            render(doc);
            let pixels = anyrender::render_to_buffer::<anyrender_vello_cpu::VelloCpuImageRenderer, _>(
                |scene| blitz_paint::paint_scene(scene, &mut doc.inner.borrow_mut(), 1.0, w, h, 0, 0),
                w,
                h,
            );
            let path = dir.join(format!("new-space-{name}.png"));
            let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&pixels).unwrap();
            println!("{}", path.display());
        };
        for (size, tag) in [((1180u32, 820u32), "mac"), ((390, 844), "phone")] {
            let log = Log::default();
            let gateway = Gateway::start(log.clone());
            let mut doc = wizard(&gateway.url, vec![space("work", "work", true)], &log);
            doc.inner.borrow_mut().set_viewport(Viewport { window_size: size, ..Default::default() });
            paint(&mut doc, size, &format!("{tag}-1-start"));
            tap(&mut doc, "new-space-next");
            tap(&mut doc, "new-space-title");
            commit_text(&mut doc, "Family");
            paint(&mut doc, size, &format!("{tag}-2-name"));
            tap(&mut doc, "new-space-next");
            paint(&mut doc, size, &format!("{tag}-3-create"));
            tap(&mut doc, "new-space-create");
            settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "new-space-bot"));
            render(&mut doc);
            paint(&mut doc, size, &format!("{tag}-4-telegram"));
            tap(&mut doc, "new-space-bot");
            paint(&mut doc, size, &format!("{tag}-4b-bot-guide"));
            press(&mut doc, Key::Named(NamedKey::Escape), false);
            tap(&mut doc, "new-space-later");
            settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
            render(&mut doc);
            tap(&mut doc, "space-read-Drive");
            paint(&mut doc, size, &format!("{tag}-5-google"));
            tap(&mut doc, "new-space-later");
            settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "new-space-done"));
            std::thread::sleep(Duration::from_millis(200));
            paint(&mut doc, size, &format!("{tag}-6-done"));
        }
    }

    #[test]
    fn on_a_phone_the_wizard_fills_the_screen_and_keeps_next_in_reach() {
        use blitz_traits::shell::Viewport;
        use margin_editor::testing::bounds;
        let log = Log::default();
        let mut doc = wizard("", Vec::new(), &log);
        doc.inner.borrow_mut().set_viewport(Viewport { window_size: (375, 667), ..Default::default() });
        render(&mut doc);
        let [x, y, w, h] = bounds(&doc, "new-space");
        assert_eq!((x, y, w, h), (0.0, 0.0, 375.0, 667.0), "a sheet over the whole screen");
        let [nx, ny, nw, nh] = bounds(&doc, "new-space-next");
        assert!(nx >= 0.0 && nx + nw <= 375.0 && ny + nh <= 667.0 && nh >= 44.0, "Next is on screen and big enough to tap: {:?}", (nx, ny, nw, nh));
        assert!(text(&doc, "new-space-wizard").contains("Step 1 of 6"), "the crumb says where you are");
    }

    #[test]
    fn a_git_import_adds_the_repository_step() {
        let labels = |import| Step::all(import).into_iter().map(Step::label).collect::<Vec<_>>();
        assert_eq!(labels(false), ["Start", "Name", "Create", "Telegram", "Google", "Done"]);
        assert_eq!(labels(true), ["Start", "Repository", "Name", "Create", "Telegram", "Google", "Done"]);
    }

    #[test]
    fn the_name_gives_the_id_and_agents_the_gateway_would() {
        let draft = Draft { title: "Family Home".into(), ..Default::default() };
        assert_eq!((draft.id(), draft.agent(), draft.review()), ("family-home".into(), "family_home".into(), "scribe_family_home".into()));
        let request = draft.request();
        assert_eq!(request.id, "family-home");
        assert_eq!(request.title.as_deref(), Some("Family Home"));
        assert_eq!((request.agent, request.review_agent, request.git_url), (None, None, None), "the gateway picks its defaults");

        let imported = Draft { import: true, git_url: " git@github.com:me/climbing-notes.git ".into(), branch: "main".into(), ..Default::default() };
        assert_eq!((imported.title(), imported.id()), ("climbing-notes".into(), "climbing-notes".into()), "an import is named after its repository");
        let request = imported.request();
        assert_eq!(request.git_url.as_deref(), Some("git@github.com:me/climbing-notes.git"));
        assert_eq!(request.branch.as_deref(), Some("main"));
        let started_empty = Draft { import: false, ..imported };
        assert_eq!(started_empty.request().git_url, None, "a URL typed before switching back to Start empty is not sent");
    }

    #[test]
    fn next_waits_for_a_usable_repository_and_a_free_id() {
        let spaces = [space("work", "work", true), space("family", "family", false)];
        let problem = |draft: &Draft, step| draft.problem(step, &spaces);
        let mut draft = Draft { import: true, ..Default::default() };
        assert!(problem(&draft, Step::Repository).unwrap().contains("address"));
        draft.git_url = "not a url".into();
        assert!(problem(&draft, Step::Repository).unwrap().contains("git@github.com"));
        draft.git_url = "https://github.com/me/notes".into();
        assert_eq!(problem(&draft, Step::Repository), None);

        let named = |title: &str| Draft { title: title.into(), ..Default::default() };
        assert_eq!(problem(&named(""), Step::Name).as_deref(), Some("Give the space a name."));
        assert!(problem(&named("!!!"), Step::Name).unwrap().contains("letters or digits"));
        assert!(problem(&named("Work"), Step::Name).unwrap().contains("WORK already uses the id work"));
        assert!(problem(&named("FAMILY"), Step::Name).unwrap().contains("archived space"), "ids compare without case");
        assert_eq!(problem(&named("Climbing"), Step::Name), None);
        let shared_agent = Draft { title: "Office".into(), agent: "work".into(), ..Default::default() };
        assert!(problem(&shared_agent, Step::Name).unwrap().contains("@work already belongs to WORK"));
        let bad_id = Draft { title: "Office".into(), id: "Office!".into(), ..Default::default() };
        assert!(problem(&bad_id, Step::Name).unwrap().contains("lowercase"));
        assert!(problem(&Draft { id: "default".into(), ..named("x") }, Step::Name).unwrap().contains("reserved"));
    }

    #[test]
    fn next_waits_for_agents_the_gateway_would_create() {
        let work = SpaceInfo { review_agent: Some("scribe_work".into()), ..space("work", "work", true) };
        let spaces = [work, space("home", "luc", false)];
        let problem = |agent: &str, review: &str| {
            Draft { title: "Garden".into(), agent: agent.into(), review: review.into(), ..Default::default() }.problem(Step::Name, &spaces)
        };
        assert_eq!(problem("", ""), None, "@garden and @scribe_garden");
        assert_eq!(problem("gardener", "scribe_gardener"), None);
        let refused = |agent, review| problem(agent, review).unwrap_or_default();
        assert!(refused("my-agent", "").contains("like @my_agent"), "ZeroClaw makes no agent with a hyphen");
        assert!(refused("My__Agent", "").contains("like @my_agent"));
        assert!(refused("", "scribe-garden").contains("like @scribe_garden"));
        assert!(refused("", "default").contains("ZeroClaw’s own agent"));
        assert!(refused("", "scribe_work").contains("@scribe_work already belongs to WORK"), "a review agent reads one space");
        assert!(refused("", "luc").contains("@luc already belongs to HOME"), "archived spaces keep their agents");
        assert!(refused("scribe_work", "").contains("already belongs to WORK"));
    }
}
