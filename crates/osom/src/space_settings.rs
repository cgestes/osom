//! External accounts belong to a space. The new-space wizard and the account editor use the same choices.
mod account;
mod connect;
mod details;
mod fields;
mod google;
mod group_privacy;
mod microsoft;
mod people;
mod reminders;
mod telegram;

use super::*;
use account::AccountCard;
use google::GoogleCard;
pub(crate) use account::{ProviderUi, summary};
pub(crate) use connect::{ConnectAccount, Connected};
use details::SpaceDetails;
use fields::CopyLine;
use group_privacy::GroupPrivacy;
use hub::{Access, Connections, GoogleAccess, MicrosoftAccess, SpaceInfo, TelegramChannel, TelegramChannelId};
use people::BotPeople;
use reminders::SpaceReminders;
pub(crate) use telegram::{BotEntry, TelegramOnboarding};

enum Action {
    RemoveBot(TelegramChannelId),
    /// Stop one person (channel, identity, their name as shown) from
    /// chatting with a bot.
    RemovePerson(TelegramChannelId, String, String),
    /// Ask Telegram what the bot's people are called (channel, and the
    /// bot's token when the gateway can't read it).
    LookUpNames(TelegramChannelId, Option<String>),
    /// Restart ZeroClaw's channels, which the gateway couldn't after a change.
    RestartChannels,
}

/// A page of a space's settings, opened from its overview.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Telegram,
    Google,
    Microsoft,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Telegram => "Telegram",
            Page::Google => GoogleAccess::TITLE,
            Page::Microsoft => MicrosoftAccess::TITLE,
        }
    }
}

/// How a connection stands, as a space's settings overview shows it: a
/// word and its tone, and a line about it.
#[derive(Clone, PartialEq)]
struct Standing {
    word: &'static str,
    tone: Tone,
    about: String,
}

impl Standing {
    fn new(word: &'static str, tone: Tone, about: impl Into<String>) -> Self {
        Self { word, tone, about: about.into() }
    }
}

/// What keeps a bot from chatting, as its badge says.
fn bot_trouble(bot: &TelegramChannel) -> Option<&'static str> {
    if bot.unconfirmed {
        Some("Assigned · status unavailable")
    } else if !bot.enabled {
        Some("Disabled on gateway")
    } else {
        None
    }
}

/// How a space's Telegram bots stand.
fn telegram_standing(bots: &[TelegramChannel]) -> Standing {
    if bots.is_empty() {
        return Standing::new("Not set up", Tone::Neutral, "Chat with this space’s agent in Telegram.");
    }
    let names = bots.iter().map(TelegramChannel::display_name).collect::<Vec<_>>().join(", ");
    match bots.iter().find_map(bot_trouble) {
        Some(trouble) => Standing::new(trouble, Tone::Warn, names),
        None => Standing::new("Connected", Tone::Ok, names),
    }
}

/// One connection on a space's settings overview: how it stands, and the
/// page that sets it up. A phone's is a row of its grouped list.
#[component]
fn SectionRow(id: String, icon: Icon, hue: Hue, title: String, standing: Standing, onclick: EventHandler<()>) -> Element {
    let ui = use_context::<Ui>();
    let Standing { word, tone, about } = standing;
    let leading = rsx! { Tile { icon, hue } };
    let accessory = rsx! { Badge { text: word, tone } };
    if (ui.phone)() {
        rsx! { margin_ui::ListRow { id, title, subtitle: about, leading, accessory, onclick } }
    } else {
        rsx! { Row { id, title, snippet: about, leading, accessory, chevron: true, onclick } }
    }
}

/// A space's connections, one row each: how it stands, and its page. A
/// phone's are a grouped list.
#[component]
fn Overview(data: Connections, page: Signal<Option<Page>>) -> Element {
    let ui = use_context::<Ui>();
    let rows = rsx! {
        SectionRow { id: "space-open-telegram", icon: Icon::Telegram, hue: Hue::Slate, title: Page::Telegram.title(),
            standing: telegram_standing(&data.telegram), onclick: move |_| page.set(Some(Page::Telegram)) }
        SectionRow { id: "space-open-google", icon: Icon::Link, hue: Hue::Plum, title: Page::Google.title(),
            standing: google::standing(&data), onclick: move |_| page.set(Some(Page::Google)) }
        // A gateway from before Microsoft 365 doesn't offer it.
        if let Some(microsoft) = MicrosoftAccess::status(&data) {
            SectionRow { id: "space-open-microsoft", icon: Icon::Inbox, hue: Hue::Slate, title: Page::Microsoft.title(),
                standing: account::standing(&microsoft), onclick: move |_| page.set(Some(Page::Microsoft)) }
        }
    };
    if (ui.phone)() {
        rsx! { margin_ui::ListSection { id: "space-connections", title: "Connections", {rows} } }
    } else {
        rsx! { Card { id: "space-connections", CardTitle { text: "Connections" } Rows { {rows} } } }
    }
}

#[component]
fn BotRow(
    bot: TelegramChannel,
    busy: bool,
    gateway: Signal<Option<Live>>,
    space_id: String,
    ontest: EventHandler<TelegramChannel>,
    onremove: EventHandler<TelegramChannelId>,
    onaddperson: EventHandler<telegram::InviteTarget>,
    onremoveperson: EventHandler<(TelegramChannelId, String, String)>,
    onlookup: EventHandler<(TelegramChannelId, Option<String>)>,
    /// The bot reads every message in its groups now.
    onprivacy: EventHandler<()>,
) -> Element {
    let test_bot = bot.clone();
    let people = bot.clone();
    let listed = bot.runs();
    let (privacy, name) = (bot.channel.clone(), bot.display_name());
    rsx! {
        div { class: "flex flex-col gap-1.5",
        div { class: "flex flex-wrap items-center gap-1.5",
            if let Some(name) = &bot.username {
                {
                    let url = model::bot_link(name);
                    rsx! { Button { label: format!("Open @{name} in Telegram"), text: format!("@{name}"), icon: Icon::Open,
                        class: "max-w-full [&>.tool-caption]:min-w-0 [&>.tool-caption]:truncate",
                        variant: Variant::Ghost, onclick: move |_| margin_runtime::open_url(&url) } }
                }
            } else {
                span { class: "min-w-0 type-ui text-ink break-all", "Gateway channel · {bot.channel}" }
                if let Some(id) = bot.bot_id {
                    span { class: PAGE_META, "Bot ID {id}" }
                }
            }
            if let Some(trouble) = bot_trouble(&bot) {
                Badge { text: trouble, tone: Tone::Warn }
            } else {
                Button { label: format!("Test {}", bot.display_name()),
                    text: "Test chat", disabled: busy, onclick: move |_| ontest.call(test_bot.clone()) }
            }
            // Only a bot added here can be disconnected here.
            if bot.channel.is_osom_bot() {
                Button { label: "Disconnect Telegram bot", text: "Disconnect", variant: Variant::Ghost,
                    disabled: busy, onclick: move |_| onremove.call(bot.channel.clone()) }
            }
        }
        GroupPrivacy { gateway, space_id, channel: privacy, name, reads_groups: bot.reads_groups.filter(|_| listed), ondone: onprivacy }
        if listed {
            BotPeople { bot: people, busy, onaddperson, onremoveperson, onlookup }
        }
        }
    }
}

#[component]
pub(super) fn SpaceSettings(
    space: SpaceInfo,
    mut busy: Signal<bool>,
    start_bot: bool,
    onupdated: EventHandler<SpaceInfo>,
    onback: EventHandler<Option<String>>,
) -> Element {
    let ui = use_context::<Ui>();
    let id = use_hook(|| space.id.clone());
    let resource_id = id.clone();
    let enabled = space.enabled;
    // The connections are read again once the gateway answers again.
    let down = use_memo(move || ui.gateway_down());
    let mut status = use_resource(move || {
        let live = ui.live();
        let id = resource_id.clone();
        let _ = down();
        async move {
            if !enabled {
                return Err("Restore this space to manage its connections.".into());
            }
            live.ok_or("Connect to the gateway to manage integrations.")?
                .zc
                .space_connections_checked(&id)
                .await
        }
    });
    let mut wizard = use_signal(|| start_bot.then_some(BotEntry::New));
    // The overview, or the page of one connection.
    let mut page = use_signal(|| start_bot.then_some(Page::Telegram));
    let readme = reminders::use_readme(space.id.clone());

    let mut notice = use_signal(|| None::<(String, Tone)>);
    let action = use_callback(move |action: Action| {
        if *busy.peek() {
            return;
        }
        let Some(live) = ui.live() else {
            return;
        };
        let id = id.clone();
        busy.set(true);
        notice.set(None);
        spawn(async move {
            let res = match action {
                Action::RemoveBot(channel) => live
                    .zc
                    .disconnect_telegram(&id, &channel)
                    .await
                    .map(|_| "Bot disconnected.".into()),
                Action::RemovePerson(channel, person, name) => live
                    .zc
                    .remove_telegram_person(&id, &channel, &person)
                    .await
                    .map(|_| format!("{name} can no longer chat with this bot.")),
                Action::LookUpNames(channel, token) => live
                    .zc
                    .look_up_telegram_names(&id, &channel, token.as_deref())
                    .await
                    .map(|found| {
                        if found.is_empty() {
                            notice.set(Some((people::NO_NAMES.into(), Tone::Info)));
                            String::new()
                        } else {
                            "Names updated from Telegram.".into()
                        }
                    }),
                Action::RestartChannels => live
                    .zc
                    .restart_channels(&id)
                    .await
                    .map(|_| "Telegram and Slack are restarting with the agent’s current tools.".into()),
            };
            match res {
                Ok(msg) => {
                    if !msg.is_empty() {
                        notice.set(Some((msg, Tone::Ok)));
                    }
                    status.restart();
                }
                Err(e) => notice.set(Some((e, Tone::Alert))),
            }
            busy.set(false);
        });
    });
    let data = status.read().clone();
    if let Some(entry) = wizard() {
        return rsx! { TelegramOnboarding {
            space: space.clone(), entry, busy, gateway: ui.live,
            onconnected: move |_| status.restart(),
            onclose: move |message: Option<String>| {
                wizard.set(None);
                if let Some(message) = message { notice.set(Some((message, Tone::Ok))); }
            },
        } };
    }
    // A gateway from before Microsoft 365 has no page for it.
    let shown = page().filter(|&open| open != Page::Microsoft || !matches!(&data, Some(Ok(d)) if d.microsoft.is_none()));
    // Back to the overview, as Back does: not while an action runs.
    let mut to_overview = move |()| {
        if !*busy.peek() {
            page.set(None);
        }
    };
    let title = space.display_title().to_owned();
    let (crumb, heading, back_label, back_text) = match shown {
        None => ("Edit space".to_string(), title.clone(), "Back to spaces".to_string(), "Spaces".to_string()),
        Some(open) => (format!("Edit space · {title}"), open.title().to_string(), format!("Back to {title}’s settings"), title),
    };
    // On a phone, the overview's rows are a grouped list, edge to edge.
    let grouped = (ui.phone)() && shown.is_none() && !down() && matches!(data, Some(Ok(_)));
    // The overview, or the open page, and the space's own details under the overview.
    let body = rsx! {
        if space.enabled && down() {
            NeedsGateway { id: "space-needs-gateway", what: "This space's Telegram and account settings show" }
        } else if space.enabled { match data {
            None => rsx! {
                div { role: "status", class: PAGE_META, "Loading connections…" }
            },
            Some(Err(e)) => rsx! {
                div { class: "flex flex-col gap-2",
                    Banner { text: e, tone: Tone::Alert }
                    div { class: "flex flex-wrap gap-2",
                        Button { label: "Retry connections", text: "Retry connections", onclick: move |_| status.restart() }
                        Button { id: "space-add-bot", label: "Add Telegram bot", text: "Add bot", icon: Icon::Telegram,
                            disabled: busy(), onclick: move |_| wizard.set(Some(BotEntry::New)) }
                    }
                }
            },
            Some(Ok(data)) => rsx! {
                if let Some(why) = &data.channels_outdated {
                    Banner {
                        text: format!("Telegram and Slack may still use the agent’s earlier tools: {why}"),
                        tone: Tone::Warn,
                        actions: rsx! { Button { label: "Restart channels", disabled: busy(),
                            onclick: move |_| action.call(Action::RestartChannels) } },
                    }
                }
                match shown {
                    None => rsx! { Overview { data: data.clone(), page } },
                    Some(Page::Telegram) => rsx! {
                        Card { class: "flex flex-col gap-2",
                            div { class: "flex flex-wrap items-center justify-between gap-2 [&>h3]:mb-0",
                                CardTitle { text: "Telegram bot", icon: Icon::Telegram }
                                Button {
                                    id: "space-add-bot", label: "Add Telegram bot", text: "Add bot", icon: Icon::Plus,
                                    disabled: busy(), onclick: move |_| wizard.set(Some(BotEntry::New)),
                                }
                            }
                            if data.telegram.is_empty() {
                                p { class: "m-0 type-ui text-muted", "Chat with this space’s agent in Telegram." }
                            }
                            for bot in data.telegram.clone() {
                                BotRow { key: "{bot.channel}", bot, busy: busy(), gateway: ui.live, space_id: space.id.clone(),
                                    ontest: move |bot| wizard.set(Some(BotEntry::Test(bot))),
                                    onremove: move |channel| action.call(Action::RemoveBot(channel)),
                                    onaddperson: move |bot| wizard.set(Some(BotEntry::Person(bot))),
                                    onremoveperson: move |(channel, person, name)| action.call(Action::RemovePerson(channel, person, name)),
                                    onlookup: move |(channel, token)| action.call(Action::LookUpNames(channel, token)),
                                    // The bot's own banner says so: only its bots are read again.
                                    onprivacy: move |_| status.restart(),
                                }
                            }
                        }
                        if !data.telegram.is_empty() {
                            SpaceReminders { readme, bots: data.telegram.clone() }
                        }
                    },
                    Some(Page::Google) => rsx! {
                        GoogleCard { connections: data.clone(), space_id: space.id.clone(), gateway: ui.live, busy, notice,
                            onchanged: move |_| status.restart(), onescape: to_overview }
                    },
                    Some(Page::Microsoft) => rsx! {
                        if let Some(microsoft) = MicrosoftAccess::status(&data) {
                            AccountCard::<MicrosoftAccess> { status: microsoft, space_id: space.id.clone(), gateway: ui.live, busy, notice,
                                onchanged: move |_| status.restart(), onescape: to_overview }
                        }
                    },
                }
            },
        } }
        if shown.is_none() {
            SpaceDetails { space, busy, onupdated, onback }
        }
    };
    rsx! {
        div { class: "min-h-0 flex-auto flex flex-col",
            // A connection's page goes back to the overview, not out of the space.
            onkeydown: move |e| if e.key() == Key::Named(NamedKey::Escape) && shown.is_some() {
                e.stop_propagation();
                to_overview(());
            },
        ui::DialogHeader { crumb, title: heading, title_id: SPACE_DIALOG_TITLE.to_string(), focus: true,
            action: rsx! {
                Button {
                    id: shown.map(|_| "space-settings-back".to_string()),
                    label: back_label,
                    icon: Icon::Back,
                    text: back_text,
                    variant: Variant::Ghost,
                    disabled: busy(),
                    onclick: move |_| if shown.is_some() { to_overview(()) } else { onback.call(None) },
                }
            },
        }
        // Pinned under the header, so what an action at the bottom says stays in view.
        if let Some((text, tone)) = notice().filter(|_| !down()) {
            div { id: "space-settings-notice", class: "shrink-0 px-3 pt-3 sm:px-5 sm:pt-4",
                Banner { text, tone,
                    actions: rsx! { Button { id: "space-settings-notice-dismiss", label: "Dismiss", text: "Dismiss", variant: Variant::Ghost,
                        onclick: move |_| notice.set(None) } } }
            }
        }
        if grouped {
            ui::GroupedBody { id: "space-settings-body", {body} }
        } else {
            div { id: "space-settings-body", class: SPACE_DIALOG_BODY, {body} }
        }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// The window with Family's settings open, on the gateway at `url`:
    /// their overview, once its connections are read.
    fn settings_of_family(url: &str) -> dioxus_native::DioxusDocument {
        settings_of_family_in(url, (1320, 860), false)
    }

    /// The same, in a window of `size`, laid out for a phone with `phone`.
    fn settings_of_family_in(url: &str, size: (u32, u32), phone: bool) -> dioxus_native::DioxusDocument {
        use crate::test_support::{in_app, open_space_settings, space_info, window_showing};
        use margin_editor::testing::{has, settle};
        use std::time::Duration;
        let mut doc = window_showing(Start::new(Some("today"), None, None), size, Workspace::default());
        in_app(&doc, |mut ui| {
            ui.phone.set(phone);
            // The window booted from this machine's setup: stop its sync.
            ui.start_sync.call(None);
            ui.sync.set(hub::Status::default());
            let zc = Arc::new(hub::ZeroClaw::new(url, Some("tok".into())));
            ui.live.set(Some(Live::of(Endpoints::new("", url, ""), None, zc)));
        });
        open_space_settings(&mut doc, space_info("family", "Family"));
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-open-google"));
        doc
    }

    /// A gateway where Family has a bot and a Google account, and could
    /// connect Microsoft 365 once it has an app registration.
    fn family_connected() -> crate::test_support::Server {
        crate::test_support::serve(|_, target, _| match target {
            "/_osom/health" => ("200 OK", "ok"),
            t if t.starts_with("/api/spaces/family/connections") => (
                "200 OK",
                r#"{"telegram":[{"channel":"telegram.osom_bot_1","username":"family_osom_bot","enabled":true}],"choices":{},"google_available":true,"google_setup":"ready","google":{"email":"sam@example.com","access":{"drive":"read","gmail":true}},"sign_in":null,"microsoft":{"setup":"needs_web_client","services":["mail","calendar"]}}"#,
            ),
            t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#),
            _ => ("200 OK", "{}"),
        })
    }

    /// The settings open on what is on and what isn't, one line each. Each
    /// opens the page that sets it up, and that page goes back to them.
    #[test]
    fn a_spaces_settings_say_what_is_on_and_open_a_page_for_each() {
        use margin_editor::testing::{has, press, render, tap, text};
        let server = family_connected();
        let mut doc = settings_of_family(&server.url);
        let telegram = text(&doc, "space-open-telegram");
        assert!(telegram.contains("Connected") && telegram.contains("@family_osom_bot"), "{telegram}");
        let google = text(&doc, "space-open-google");
        assert!(google.contains("Connected") && google.contains("sam@example.com") && google.contains("Google Drive"), "{google}");
        let microsoft = text(&doc, "space-open-microsoft");
        assert!(microsoft.contains("Not connected") && microsoft.contains("Outlook mail"), "{microsoft}");
        assert!(!has(&doc, "space-google-choices") && !has(&doc, "space-add-bot"), "no settings until one is opened");
        assert!(has(&doc, "space-details-toggle"), "the space's own details stay below");

        tap(&mut doc, "space-open-telegram");
        assert!(has(&doc, "space-add-bot") && !has(&doc, "space-connections"));
        assert!(text(&doc, "spaces-dialog").contains("Edit space · Family"));
        tap(&mut doc, "space-settings-back");
        assert!(has(&doc, "space-connections"));

        tap(&mut doc, "space-open-google");
        render(&mut doc);
        assert!(has(&doc, "space-google") && !has(&doc, "space-details-toggle"));
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(has(&doc, "space-connections"), "Escape goes back to the overview, not out of the space");
        press(&mut doc, Key::Named(NamedKey::Escape), false);
        assert!(!has(&doc, "space-connections") && has(&doc, "space-edit-family"), "and from there to the spaces");
    }

    /// Paint the overview and a page to `target/topics-shots/space-settings-*.png`,
    /// on a Mac's window and on a phone. `cargo test -p osom space_settings_shots -- --ignored`
    #[test]
    #[ignore = "writes screenshots"]
    fn space_settings_shots() {
        use margin_editor::testing::{render, settle, tap};
        use std::time::Duration;
        let server = family_connected();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("target/topics-shots");
        for (size, tag) in [((1180u32, 820u32), "mac"), ((390, 844), "phone")] {
            let mut doc = settings_of_family_in(&server.url, size, tag == "phone");
            let paint = |doc: &mut dioxus_native::DioxusDocument, name: &str| {
                settle(doc, Duration::from_millis(300), |_| false);
                render(doc);
                margin_ui::testing::write_png(doc, dir.join(format!("space-settings-{tag}-{name}.png")));
            };
            paint(&mut doc, "1-overview");
            tap(&mut doc, "space-open-google");
            paint(&mut doc, "2-google");
        }
    }

    /// The window runs no Tokio runtime of its own: a Google sign-in left
    /// open in a browser waits on the hub's timer, not one that panics here.
    #[test]
    fn a_pending_google_sign_in_waits_without_its_own_runtime() {
        use margin_editor::testing::{open, render, text};
        let mut doc = open(VirtualDom::new(|| {
            let gateway = use_signal(|| Live::new(Endpoints::new("", "http://127.0.0.1:9", "")).ok());
            rsx! { div { id: "pending-google", account::Pending::<GoogleAccess> { space: "family", gateway, reload: |_| {} } } }
        }));
        render(&mut doc);
        assert!(text(&doc, "pending-google").contains("Check sign-in"));
    }

    /// What an action says shows above the settings, which scroll: a
    /// sign-in started at the bottom of a long page fails in view.
    #[test]
    fn what_an_action_says_stays_in_view_above_the_settings_that_scroll() {
        use crate::test_support::serve;
        use margin_editor::testing::{has, render, settle, tap, text};
        use std::time::Duration;
        let server = serve(|_, target, _| match target {
            "/_osom/health" => ("200 OK", "ok"),
            t if t.starts_with("/api/spaces/family/connections/google/start") => ("422 Unprocessable Entity", "Failed to deserialize the JSON body"),
            t if t.starts_with("/api/spaces/family/connections") => {
                ("200 OK", r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#)
            }
            t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#),
            _ => ("200 OK", "{}"),
        });
        let mut doc = settings_of_family(&server.url);
        assert!(!has(&doc, "space-open-microsoft"), "a gateway from before Microsoft 365 doesn't offer it");
        tap(&mut doc, "space-open-google");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-choices"));
        tap(&mut doc, "space-google-read-Drive");
        tap(&mut doc, "space-google-start");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-settings-notice"));
        render(&mut doc);
        assert!(text(&doc, "space-settings-notice").contains("Failed to deserialize"), "{}", text(&doc, "space-settings-notice"));
        let inside = |id: &str| doc.inner.borrow().query_selector(&format!("#space-settings-body #{id}")).unwrap().is_some();
        assert!(inside("space-google-choices") && !inside("space-settings-notice"), "the notice is pinned, out of what scrolls");
        tap(&mut doc, "space-settings-notice-dismiss");
        assert!(!has(&doc, "space-settings-notice"));
    }

    /// Sign-in started at the bottom of the long setup guide, which then
    /// goes: what comes next shows where the dialog was scrolled to, not
    /// blank space past the end of what is left.
    #[test]
    fn google_sign_in_started_below_its_setup_guide_shows_what_comes_next() {
        use crate::test_support::serve;
        use margin_editor::testing::{commit_text, has, render, settle, tap};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;
        let started = Arc::new(AtomicBool::new(false));
        let server = serve({
            let started = started.clone();
            move |_, target, _| match target {
                "/_osom/health" => ("200 OK", "ok".to_string()),
                "/health" => ("200 OK", "{}".to_string()),
                t if t.starts_with("/api/spaces/family/connections/google/start") => {
                    started.store(true, Ordering::Relaxed);
                    ("200 OK", "{}".to_string())
                }
                t if t.starts_with("/api/spaces/family/connections") => {
                    let sign_in = if started.load(Ordering::Relaxed) {
                        r#"{"stage":"waiting","url":"https://accounts.google.com/o/oauth2/v2/auth?x","access":{"drive":"read"}}"#
                    } else {
                        "null"
                    };
                    ("200 OK", format!(r#"{{"telegram":[],"choices":{{}},"google_available":false,"google_setup":"needs_web_client","google":null,"sign_in":{sign_in}}}"#))
                }
                t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#.to_string()),
                _ => ("200 OK", "{}".to_string()),
            }
        });
        let mut doc = settings_of_family(&server.url);
        tap(&mut doc, "space-open-google");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-client"));
        tap(&mut doc, "space-google-read-Drive");
        tap(&mut doc, "space-google-client");
        commit_text(&mut doc, r#"{"web":{"client_id":"x","client_secret":"y","redirect_uris":["http://127.0.0.1/_osom/google/callback"]}}"#);
        // Scrolled to the bottom of the guide, where the JSON goes.
        let body = margin_editor::testing::id(&doc, "space-settings-body");
        doc.inner.borrow_mut().scroll_by(body, 0.0, 10_000.0, blitz_dom::ScrollBehavior::Instant);
        render(&mut doc);
        tap(&mut doc, "space-google-start");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-google-continue"));
        render(&mut doc);
        let (offset, end) = {
            let dom = doc.inner.borrow();
            let node = dom.get_node(body).unwrap();
            (node.scroll_offset().y, f64::from(node.final_layout().scroll_height()))
        };
        assert!(offset <= end, "scrolled to {offset}, past the end of what is left ({end})");
    }

    /// A gateway that offers Microsoft 365 shows its card beside Google's.
    /// The space's own app registration goes with the sign-in, which then
    /// waits on Microsoft's page.
    #[test]
    fn microsoft_365_signs_in_with_the_spaces_own_app_registration() {
        use crate::test_support::serve;
        use margin_editor::testing::{attribute, commit_text, has, render, settle, tap};
        use std::sync::Mutex;
        use std::time::Duration;
        let started = Arc::new(Mutex::new(None::<String>));
        let server = serve({
            let started = started.clone();
            move |_, target, body| match target {
                "/_osom/health" => ("200 OK", "ok".to_string()),
                "/health" => ("200 OK", "{}".to_string()),
                t if t.starts_with("/api/spaces/family/connections/microsoft/start") => {
                    *started.lock().unwrap() = Some(body.to_string());
                    ("200 OK", "{}".to_string())
                }
                t if t.starts_with("/api/spaces/family/connections") => {
                    let sign_in = if started.lock().unwrap().is_some() {
                        r#"{"stage":"waiting","url":"https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/authorize?x","access":{"mail":true}}"#
                    } else {
                        "null"
                    };
                    let microsoft = format!(r#"{{"setup":"needs_web_client","services":["mail","calendar"],"sign_in":{sign_in}}}"#);
                    ("200 OK", format!(r#"{{"telegram":[],"choices":{{}},"google_available":true,"google_setup":"ready","google":null,"sign_in":null,"microsoft":{microsoft}}}"#))
                }
                t if t.starts_with("/api/spaces") => ("200 OK", r#"[{"id":"family","title":"Family","agent":"family","enabled":true}]"#.to_string()),
                _ => ("200 OK", "{}".to_string()),
            }
        });
        let mut doc = settings_of_family(&server.url);
        assert!(has(&doc, "space-open-google"), "beside Google");
        tap(&mut doc, "space-open-microsoft");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-microsoft-client-id"));
        assert!(has(&doc, "space-microsoft-guide"), "Entra's guide");
        tap(&mut doc, "space-microsoft-read-Mail");
        let disabled = |doc: &dioxus_native::DioxusDocument| attribute(doc, "space-microsoft-start", "disabled").is_some();
        assert!(disabled(&doc), "no app registration yet");
        for (field, value) in [("space-microsoft-client-id", "app-id"), ("space-microsoft-tenant", "contoso.onmicrosoft.com"), ("space-microsoft-secret", "s3cret")] {
            tap(&mut doc, field);
            commit_text(&mut doc, value);
        }
        render(&mut doc);
        assert!(!disabled(&doc), "all three fields are in");
        tap(&mut doc, "space-microsoft-start");
        settle(&mut doc, Duration::from_secs(10), |doc| has(doc, "space-microsoft-continue"));
        let sent = started.lock().unwrap().clone().unwrap();
        for wanted in [r#""access":{"mail":true}"#, "/_osom/microsoft/callback", r#"\"client_id\":\"app-id\""#, "contoso.onmicrosoft.com", "s3cret"] {
            assert!(sent.contains(wanted), "{wanted} missing from {sent}");
        }
        assert!(!has(&doc, "space-microsoft-client-id"), "the form goes once the sign-in waits on Microsoft");
    }
}

/// A bot for the tests: `telegram.osom_bot_<n>`, named `family_osom_bot`,
/// with `people`.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn test_bot(n: u64, people: &[&str]) -> TelegramChannel {
    TelegramChannel {
        username: Some("family_osom_bot".into()),
        people: people.iter().map(|p| p.to_string()).collect(),
        ..TelegramChannel::new(TelegramChannelId::osom_bot(n))
    }
}
