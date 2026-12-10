//! What the apps and the gateway share about a space: the names of a space
//! and its agents (`names`), and the non-secret part of its external
//! connections: Google and Microsoft accounts (`provider`, `google`,
//! `microsoft`) and Telegram bots.
use std::collections::BTreeMap;

pub mod google;
pub mod microsoft;
pub mod names;
pub mod provider;

pub use google::*;
pub use microsoft::*;
pub use provider::{Access, Account, ClientSetup, Permission, PermissionGroup, ProviderAccess, ProviderStatus, ScopeState, Service, SignIn, asked};

use serde::{Deserialize, Serialize};

/// Connection preferences initially chosen during space creation. Google also requires consent.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConnectionChoices {
    pub telegram: bool,
    pub google: GoogleAccess,
}
impl ConnectionChoices {
    pub fn empty(&self) -> bool {
        !self.telegram && !self.google.any()
    }
}

/// A ZeroClaw Telegram channel: `telegram.<alias>`, as an agent's
/// `channels` list names it. Its people are in the peer group
/// `telegram_<alias>`, its settings under `/channels/telegram/<alias>`.
/// A bot added through Osom has the alias `osom_bot_<its Telegram id>`.
/// JSON carries it as the plain string.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TelegramChannelId(String);

impl TelegramChannelId {
    const PREFIX: &str = "telegram.";
    const OSOM_BOT: &str = "osom_bot_";

    /// `None` for another kind of channel, or `telegram.` with no alias.
    pub fn parse(channel: &str) -> Option<Self> {
        let alias = channel.strip_prefix(Self::PREFIX)?;
        (!alias.is_empty()).then(|| Self(channel.to_owned()))
    }

    pub fn from_alias(alias: &str) -> Self {
        Self(format!("{}{alias}", Self::PREFIX))
    }

    /// The channel of a bot added through Osom.
    pub fn osom_bot(bot_id: u64) -> Self {
        Self::from_alias(&format!("{}{bot_id}", Self::OSOM_BOT))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn alias(&self) -> &str {
        &self.0[Self::PREFIX.len()..]
    }

    /// Whether the bot was added through Osom (and so can be removed there).
    pub fn is_osom_bot(&self) -> bool {
        self.osom_bot_id().is_some()
    }

    /// The Telegram id of a bot added through Osom.
    pub fn osom_bot_id(&self) -> Option<u64> {
        let id = self.alias().strip_prefix(Self::OSOM_BOT)?;
        id.bytes().all(|b| b.is_ascii_digit()).then(|| id.parse().ok()).flatten()
    }

    /// The peer group that lists who may chat with the bot.
    pub fn peer_group(&self) -> String {
        format!("telegram_{}", self.alias())
    }

    /// Where ZeroClaw's config keeps that peer group.
    pub fn peer_group_path(&self) -> String {
        format!("/peer_groups/{}", self.peer_group())
    }

    /// Where ZeroClaw's config keeps this bot's settings.
    pub fn settings_path(&self) -> String {
        format!("/channels/telegram/{}", self.alias())
    }
}

impl From<TelegramChannelId> for String {
    fn from(id: TelegramChannelId) -> String {
        id.0
    }
}

impl TryFrom<String> for TelegramChannelId {
    type Error = String;
    fn try_from(channel: String) -> Result<Self, String> {
        Self::parse(&channel).ok_or_else(|| format!("{channel:?} is not a Telegram channel"))
    }
}

impl PartialEq<&str> for TelegramChannelId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl std::fmt::Display for TelegramChannelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A bot whose token Telegram verified. Only the public identity leaves the gateway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedBot {
    pub channel: TelegramChannelId,
    pub username: String,
    /// Whether the bot sees every message in its groups ([`TelegramChannel::reads_groups`]);
    /// `None` from a gateway too old to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads_groups: Option<bool>,
}

impl VerifiedBot {
    pub fn is_bot_identity(&self, identity: &str) -> bool {
        let identity = identity.trim().trim_start_matches('@');
        self.username.eq_ignore_ascii_case(identity)
            || self.channel.osom_bot_id().is_some_and(|id| id.to_string() == identity)
    }
}

/// Where a one-time Start link stands, for the device that asked for it.
/// `person` names the Telegram account that tapped Start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum TelegramClaim {
    Waiting { link: String, expires_in: u64 },
    Connected { channel: TelegramChannelId, username: String, person: String },
    Expired,
    Failed { message: String },
}

/// An invite link to a bot ZeroClaw already runs: whoever opens it first in
/// Telegram and taps Start can chat with the bot. `id` reads where it stands
/// (as a [`TelegramClaim`]) or cancels it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramInvite {
    pub id: String,
    pub link: String,
    pub expires_in: u64,
}

/// A Telegram group as the space's bots see it, from Telegram's `getChat`.
/// Only its title leaves the gateway, never a bot's token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramChat {
    pub chat_id: String,
    /// The group's name in Telegram; `None` when Telegram couldn't be asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Telegram says none of the space's bots is in it: one was removed,
    /// or the group is gone (a basic group that became a supergroup gets a
    /// new id).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelegramHealth {
    Listening,
    Inactive,
    Error,
    Unsupported,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TelegramChannel {
    pub channel: TelegramChannelId,
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<u64>,
    /// Older gateways only returned enabled channels.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Only the agent binding was visible. The gateway could not confirm the channel itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unconfirmed: bool,
    /// Who may chat with the bot: Telegram usernames and numeric user IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
    /// What Telegram calls the numeric `people`, by ID. Telegram tells only
    /// the bot, so the gateway asks with the bot's token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, TelegramName>,
    /// The gateway can read the bot's token in ZeroClaw's config, so it asks
    /// Telegram as the bot without being given the token. Otherwise asking
    /// takes the token pasted; an older gateway never says it can.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub token_readable: bool,
    /// Whether the bot sees every message in its groups: Telegram's group
    /// privacy is off. With it on, which is how BotFather makes a bot, a
    /// group's bot sees only the messages that mention it or reply to it
    /// (unless it is an admin there), so the agent misses most of a topic's
    /// group. `None` when the gateway couldn't ask Telegram.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads_groups: Option<bool>,
    /// The person who connected the bot in Osom, as the gateway noted it
    /// (a numeric ID or a username); `None` for a bot added elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_by: Option<String>,
}

/// A Telegram account as Telegram shows it: the name its owner chose, and
/// their @username if they set one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelegramName {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub first: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

impl TelegramName {
    /// "First Last (@username)", "First Last" or "@username"; `None` when
    /// Telegram gave neither.
    pub fn display(&self) -> Option<String> {
        let full = [self.first.trim(), self.last.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let username = self.username.as_deref().map(str::trim).filter(|u| !u.is_empty());
        match (full.is_empty(), username) {
            (false, Some(user)) => Some(format!("{full} (@{user})")),
            (false, None) => Some(full),
            (true, Some(user)) => Some(format!("@{user}")),
            (true, None) => None,
        }
    }
}

/// Whether `identity`, one of a bot's people, is a numeric user ID rather
/// than a username.
pub fn is_telegram_id(identity: &str) -> bool {
    let identity = identity.trim().trim_start_matches('@');
    !identity.is_empty() && identity.bytes().all(|b| b.is_ascii_digit())
}

/// How to name one of a bot's people: `@name`, or a numeric user ID.
pub fn telegram_person(identity: &str) -> String {
    let identity = identity.trim().trim_start_matches('@');
    if is_telegram_id(identity) {
        format!("Telegram ID {identity}")
    } else {
        format!("@{identity}")
    }
}

/// The bot a space's reminders go out through, unless a chat has a bot of
/// its own: the first of its bots ZeroClaw runs. Whose DM the space's
/// reminders go to is its [`TelegramChannel::owner`].
pub fn sending_bot(bots: &[TelegramChannel]) -> Option<&TelegramChannel> {
    bots.iter().find(|b| b.runs())
}

impl TelegramChannel {
    /// A bot ZeroClaw runs on `channel`, with no one let in yet.
    pub fn new(channel: TelegramChannelId) -> Self {
        Self {
            channel,
            username: None,
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: Vec::new(),
            names: BTreeMap::new(),
            token_readable: false,
            reads_groups: None,
            connected_by: None,
        }
    }

    /// Whether ZeroClaw runs the bot: it is on, and ZeroClaw confirmed it.
    pub fn runs(&self) -> bool {
        self.enabled && !self.unconfirmed
    }

    /// The person who connected the bot, as one of its people: who the
    /// gateway noted (`connected_by`); for a bot added elsewhere, its first
    /// person. `None` once the person noted can't chat with it any more:
    /// their reminders may be private, so no one else gets them.
    pub fn owner(&self) -> Option<&str> {
        let same = |a: &str, b: &str| a.trim().trim_start_matches('@').eq_ignore_ascii_case(b.trim().trim_start_matches('@'));
        let person = match self.connected_by.as_deref() {
            Some(by) => self.people.iter().find(|p| same(p, by)),
            None => self.people.first(),
        };
        person.map(|p| p.trim()).filter(|p| !p.is_empty())
    }

    pub fn display_name(&self) -> String {
        self.username
            .as_ref()
            .map(|name| format!("@{name}"))
            .unwrap_or_else(|| self.channel.to_string())
    }

    /// How to show `identity`, one of `people`, and a quieter detail:
    /// "Sam Kim (@sam_k)" with "ID 4242" once Telegram named that ID,
    /// [`telegram_person`] and no detail otherwise.
    pub fn person(&self, identity: &str) -> (String, Option<String>) {
        let id = identity.trim().trim_start_matches('@');
        match self.names.get(id).and_then(TelegramName::display) {
            Some(name) => (name, Some(format!("ID {id}"))),
            None => (telegram_person(identity), None),
        }
    }

    /// Whether some of `people` are numeric IDs Telegram hasn't named yet.
    pub fn has_unnamed_ids(&self) -> bool {
        self.people
            .iter()
            .any(|p| is_telegram_id(p) && self.names.get(p.trim()).and_then(TelegramName::display).is_none())
    }
}

fn enabled() -> bool {
    true
}

/// Gmail supplied by ZeroClaw's existing Google Workspace tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GatewayGmail {
    Connected { email: String },
    Configured { email: Option<String> },
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connections {
    pub telegram: Vec<TelegramChannel>,
    pub choices: ConnectionChoices,
    pub google_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_setup: Option<ClientSetup>,
    #[serde(default)]
    pub google_detached: bool,
    pub google: Option<GoogleAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_gmail: Option<GatewayGmail>,
    pub sign_in: Option<GoogleSignIn>,
    /// The Google services the gateway knows, by [`Service::key`]: names,
    /// so an app ignores one it doesn't know. Empty from a gateway too old
    /// to list them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub google_services: Vec<String>,
    /// The space's Microsoft 365 account. `None` from a gateway that can't
    /// connect one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microsoft: Option<MicrosoftStatus>,
    /// Why ZeroClaw's Telegram and Slack channels may still have an agent's
    /// earlier tools: the gateway couldn't restart them after a change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels_outdated: Option<String>,
}

impl Connections {
    /// The space's Google connection, as [`Connections::microsoft`] gives
    /// Microsoft's. Google's fields came first, so they keep their own
    /// names. A gateway that says neither how it is set up nor that it can
    /// sign in is too old to say, and takes only the access to start one.
    pub fn google_status(&self) -> ProviderStatus<GoogleAccess> {
        ProviderStatus {
            setup: self.google_setup.or(self.google_available.then_some(ClientSetup::Ready)),
            account: self.google.clone(),
            detached: self.google_detached,
            sign_in: self.sign_in.clone(),
            choice: self.choices.google,
            services: self.google_services.clone(),
            legacy: self.google_setup.is_none(),
        }
    }

    /// Report `google` in Google's own fields, as [`Connections::google_status`]
    /// reads them.
    pub fn set_google(&mut self, google: ProviderStatus<GoogleAccess>) {
        self.google_available = google.available();
        self.google_setup = google.setup;
        self.google_detached = google.detached;
        self.google = google.account;
        self.sign_in = google.sign_in;
        self.choices.google = google.choice;
        self.google_services = google.services;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_telegram_channel_id_names_its_alias_peer_group_and_settings() {
        let osom = TelegramChannelId::osom_bot(4821);
        assert_eq!(osom.as_str(), "telegram.osom_bot_4821");
        assert_eq!((osom.alias(), osom.osom_bot_id()), ("osom_bot_4821", Some(4821)));
        assert_eq!(osom.peer_group(), "telegram_osom_bot_4821");
        assert_eq!(osom.peer_group_path(), "/peer_groups/telegram_osom_bot_4821");
        assert_eq!(osom.settings_path(), "/channels/telegram/osom_bot_4821");
        assert_eq!(TelegramChannelId::parse("telegram.osom_bot_4821"), Some(osom));

        let home = TelegramChannelId::parse("telegram.home").unwrap();
        assert_eq!((home.alias(), home.osom_bot_id(), home.is_osom_bot()), ("home", None, false));
        assert_eq!(TelegramChannelId::from_alias("home"), home);
        for not_a_bot in ["slack.main", "telegram.", "telegram", "telegramhome"] {
            assert_eq!(TelegramChannelId::parse(not_a_bot), None, "{not_a_bot}");
        }
        assert_eq!(TelegramChannelId::parse("telegram.osom_bot_12a").unwrap().osom_bot_id(), None);

        // JSON carries the plain string, and refuses anything else.
        let bot: VerifiedBot = serde_json::from_str(r#"{"channel":"telegram.osom_bot_7","username":"b"}"#).unwrap();
        assert_eq!((bot.channel.osom_bot_id(), serde_json::to_value(&bot).unwrap()["channel"].as_str()), (Some(7), Some("telegram.osom_bot_7")));
        assert!(serde_json::from_str::<VerifiedBot>(r#"{"channel":"slack.main","username":"b"}"#).is_err());
        assert_eq!(bot.reads_groups, None, "an older gateway doesn't say whether the bot reads groups");
    }

    #[test]
    fn each_google_service_names_its_scopes_and_apis() {
        let everything = GoogleAccess { drive: Access::Write, gmail: true, docs: Access::Write, sheets: Access::Read, calendar: Access::Write };
        assert_eq!(
            everything.scope_names(),
            ["userinfo.email", "drive.readonly", "drive.file", "gmail.readonly", "documents", "spreadsheets.readonly", "calendar.readonly", "calendar.events"]
        );
        assert_eq!(everything.scopes()[0], "https://www.googleapis.com/auth/userinfo.email");
        assert_eq!(everything.apis().len(), 5);
        let calendar = GoogleAccess { calendar: Access::Read, ..Default::default() };
        assert_eq!(calendar.scope_names(), ["userinfo.email", "calendar.readonly"], "Calendar doesn't need Drive's file list");
        assert_eq!(calendar.apis(), [("Google Calendar API", "calendar-json.googleapis.com")]);
        let sheets = GoogleAccess { sheets: Access::Write, ..Default::default() };
        assert_eq!(sheets.scope_names(), ["userinfo.email", "drive.metadata.readonly", "spreadsheets"]);
        assert_eq!(
            sheets.apis().iter().map(|(_, id)| *id).collect::<Vec<_>>(),
            ["drive.googleapis.com", "sheets.googleapis.com"],
            "Sheets are found through Drive"
        );
        assert!(GoogleAccess::default().apis().is_empty());

        // Gmail stays read-only, whatever a caller asks for.
        let mut gmail = GoogleAccess::default();
        gmail.set(GoogleService::Gmail, Access::Write);
        assert_eq!((gmail.gmail, gmail.level(GoogleService::Gmail)), (true, Access::Read));
        assert_eq!(GoogleService::Gmail.scopes(Access::Write), ["gmail.readonly"]);
        assert_eq!(GoogleService::Drive.level_label(Access::Write), "Read + upload");
        assert_eq!(GoogleService::Docs.level_label(Access::Write), "Read + edit");
        assert_eq!(GoogleService::of_drive_mime("application/vnd.google-apps.spreadsheet"), Some(GoogleService::Sheets));
        assert_eq!(GoogleService::of_drive_mime("application/pdf"), None);
        // Every service that can change something says what.
        for service in GoogleService::ALL {
            assert_eq!(service.change().is_some(), service.most() == Access::Write, "{service:?}");
        }
        let read_sheets = GoogleAccess { sheets: Access::Read, ..Default::default() };
        assert!(read_sheets.within(everything) && !everything.within(read_sheets) && !sheets.within(everything));
        assert_eq!(everything.declined(read_sheets), GoogleAccess { sheets: Access::Off, ..everything });
        for name in everything.scope_names().into_iter().chain(["drive.metadata.readonly", "documents.readonly", "spreadsheets"]) {
            assert!(!GoogleAccess::scope_purpose(name).is_empty(), "{name} has no purpose");
        }
    }

    /// Each permission as "Service: name State", in the order shown.
    fn shown(account: &GoogleAccount) -> Vec<String> {
        account
            .permissions()
            .iter()
            .flat_map(|(service, items)| items.iter().map(|p| format!("{}: {} {:?}", service.label(), p.name(), p.state)))
            .collect()
    }

    #[test]
    fn each_scope_reads_as_its_service_and_what_it_allows() {
        use GoogleService::*;
        use PermissionGroup::{Account, Other, Service};
        for (scope, group, name) in [
            ("https://www.googleapis.com/auth/gmail.readonly", Service(Gmail), "gmail.readonly"),
            ("drive.file", Service(Drive), "drive.file"),
            ("https://www.googleapis.com/auth/drive.metadata.readonly", Service(Drive), "drive.metadata.readonly"),
            ("https://www.googleapis.com/auth/documents", Service(Docs), "documents"),
            ("https://www.googleapis.com/auth/spreadsheets.readonly", Service(Sheets), "spreadsheets.readonly"),
            ("https://www.googleapis.com/auth/calendar.events", Service(Calendar), "calendar.events"),
            ("email", Account, "userinfo.email"),
            ("openid", Account, "openid"),
            ("https://www.googleapis.com/auth/tasks.readonly", Other, "tasks.readonly"),
        ] {
            assert_eq!((GoogleAccess::scope_group(scope), GoogleAccess::scope_name(scope)), (group, name), "{scope}");
        }
        let permission = |scope: &str| GooglePermission::new(scope.into(), ScopeState::Granted);
        assert_eq!(permission("https://www.googleapis.com/auth/gmail.readonly").purpose(), "Search and read Gmail, without sending");
        assert_eq!(permission("https://www.googleapis.com/auth/tasks.readonly").purpose(), "tasks.readonly", "an unknown scope shows its name");
        assert!(!permission("openid").purpose().is_empty());
    }

    #[test]
    fn narrowing_a_service_in_osom_keeps_the_broader_scope_google_granted() {
        let asked = GoogleAccess { drive: Access::Write, docs: Access::Write, sheets: Access::Write, ..Default::default() };
        let account = |access: GoogleAccess| GoogleAccount {
            email: "family@example.test".into(),
            access,
            scopes: Some(asked.scopes()),
            requested: Some(asked),
        };
        // Docs and Sheets narrowed to reading, Drive turned off.
        let narrowed = account(GoogleAccess { docs: Access::Read, sheets: Access::Read, ..Default::default() });
        assert_eq!(narrowed.access.granted_by(narrowed.scopes.as_ref().unwrap()), narrowed.access, "nothing was lost");
        assert_eq!(narrowed.ask_again(), None, "nothing to ask Google for");
        assert!(shown(&narrowed).iter().all(|line| !line.ends_with("Declined")), "{:?}", shown(&narrowed));
        assert!(shown(&narrowed).contains(&"Google Docs: documents Granted".to_string()), "{:?}", shown(&narrowed));
        assert!(GoogleAccess::scope_covers("https://www.googleapis.com/auth/documents", "documents.readonly"));
        assert!(!GoogleAccess::scope_covers("documents.readonly", "documents"), "a narrower scope covers no broader one");
    }

    #[test]
    fn a_connected_account_lists_what_google_granted_by_service() {
        let asked = GoogleAccess { drive: Access::Write, gmail: true, docs: Access::Write, ..Default::default() };
        // Docs unticked on Google's screen, then Drive narrowed to reading in Osom.
        let granted = GoogleAccess { drive: Access::Write, gmail: true, ..Default::default() };
        let mut scopes = granted.scopes();
        scopes.push("openid".into());
        let account = GoogleAccount {
            email: "family@example.test".into(),
            access: GoogleAccess { drive: Access::Read, gmail: true, ..Default::default() },
            scopes: Some(scopes),
            requested: Some(asked),
        };
        assert_eq!(
            shown(&account),
            [
                "Google Drive: drive.readonly Granted",
                "Google Drive: drive.file Unused",
                "Gmail: gmail.readonly Granted",
                "Google Docs: documents Declined",
                "Google account: userinfo.email Granted",
                "Google account: openid Granted",
            ]
        );
        let services = account.permissions().into_iter().map(|(service, _)| service).collect::<Vec<_>>();
        let service = PermissionGroup::Service;
        assert_eq!(services, [service(GoogleService::Drive), service(GoogleService::Gmail), service(GoogleService::Docs), PermissionGroup::Account], "one group per service");
        assert_eq!(
            account.ask_again(),
            Some(GoogleAccess { docs: Access::Write, ..account.access }),
            "asking again adds what Google declined, not what was turned off in Osom"
        );
        assert_eq!(GoogleAccount { requested: Some(granted), ..account.clone() }.ask_again(), None, "nothing is missing");

        let older = GoogleAccount { scopes: None, requested: None, ..account.clone() };
        assert_eq!(
            shown(&older),
            ["Google Drive: drive.readonly Granted", "Gmail: gmail.readonly Granted", "Google account: userinfo.email Granted"],
            "without Google's answer, only what the space uses, which Google granted"
        );
        assert_eq!(older.ask_again(), None);

        let shuffled = GoogleAccount {
            scopes: Some(["drive.file", "calendar.events", "drive.metadata.readonly", "openid", "calendar.readonly", "drive.readonly", "email"].map(String::from).into()),
            ..account.clone()
        };
        assert_eq!(
            shown(&shuffled).iter().map(|line| line.split(' ').nth_back(1).unwrap()).collect::<Vec<_>>(),
            ["drive.readonly", "drive.metadata.readonly", "drive.file", "gmail.readonly", "documents", "calendar.readonly", "calendar.events", "userinfo.email", "openid"],
            "each service reads before it changes, Drive's file list between"
        );

        let ended = GoogleAccount { scopes: Some(vec![]), ..account };
        assert!(shown(&ended).iter().all(|line| line.ends_with("Declined")));
        assert_eq!(ended.ask_again(), Some(ended.access), "after Google ends a sign-in, sign in again with what the space uses");
    }

    #[test]
    fn each_service_keeps_the_level_its_granted_scopes_allow() {
        let all = GoogleAccess { drive: Access::Write, gmail: true, docs: Access::Read, sheets: Access::Write, calendar: Access::Write };
        assert_eq!(all.granted_by(&all.scopes()), all);
        let read_only = GoogleAccess { drive: Access::Read, sheets: Access::Read, calendar: Access::Read, ..Default::default() };
        assert_eq!(all.granted_by(&read_only.scopes()), read_only, "a service granted only its read scope keeps read access");
        assert_eq!(all.granted_by(&["drive.readonly", "spreadsheets.readonly", "calendar.readonly"]), read_only, "short names count too");
        let calendar = GoogleAccess { calendar: Access::Write, ..Default::default() };
        assert_eq!(calendar.granted_by(&["calendar"]), calendar, "Calendar's full scope covers both");
        assert_eq!(calendar.granted_by(&["calendar.events"]), GoogleAccess::default(), "events alone can't list the calendars");
        let docs = GoogleAccess { docs: Access::Read, ..Default::default() };
        assert_eq!(docs.granted_by(&[format!("{GOOGLE_SCOPES}documents.readonly")]), GoogleAccess::default(), "without Drive, documents are found through Drive's file list");
        assert_eq!(docs.granted_by(&docs.scopes()), docs);
        assert_eq!(docs.union(GoogleAccess { docs: Access::Write, gmail: true, ..Default::default() }), GoogleAccess { docs: Access::Write, gmail: true, ..Default::default() });
    }

    #[test]
    fn an_off_service_is_left_out_so_older_readers_still_read_the_rest() {
        let before: GoogleAccess = serde_json::from_str(r#"{"drive":"read","gmail":true,"docs":"off","sheets":"write"}"#).unwrap();
        assert_eq!(before.calendar, Access::Off);
        assert_eq!(serde_json::to_value(before).unwrap(), serde_json::json!({"drive":"read","gmail":true,"sheets":"write"}), "an off service is left out");
        assert_eq!(serde_json::to_value(GoogleAccess::default()).unwrap(), serde_json::json!({}));
        let calendar = GoogleAccess { calendar: Access::Read, ..before };
        assert_eq!(serde_json::to_value(calendar).unwrap()["calendar"], "read");
        assert!(serde_json::from_str::<GoogleAccess>(r#"{"photos":"read"}"#).is_err(), "an unknown service is refused");
    }

    #[test]
    fn the_apps_offer_only_the_google_services_the_gateway_knows() {
        for service in GoogleService::ALL {
            let mut access = GoogleAccess::default();
            access.set(service, Access::Read);
            assert!(serde_json::to_value(access).unwrap().get(service.key()).is_some(), "{service:?} is `{}` in GoogleAccess", service.key());
        }
        let older: Connections = serde_json::from_str(r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#).unwrap();
        assert_eq!(older.google_status().known_services(), GoogleService::UNLISTED, "a gateway that doesn't list them knows the first four");
        let newer: Connections =
            serde_json::from_str(r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null,"google_services":["sheets","photos","calendar","drive"]}"#).unwrap();
        assert_eq!(newer.google_status().known_services(), [GoogleService::Drive, GoogleService::Sheets, GoogleService::Calendar], "in the apps' order, without one this app doesn't know");
    }

    /// The gateway reports Google's connection in Google's own fields, and
    /// the apps read back what it sent.
    #[test]
    fn googles_connection_reads_back_from_its_own_fields() {
        let mut connections: Connections = serde_json::from_str(r#"{"telegram":[],"choices":{},"google_available":false,"google":null,"sign_in":null}"#).unwrap();
        assert!(connections.google_status().legacy, "a gateway that doesn't say how it is set up");
        let google = ProviderStatus {
            setup: Some(ClientSetup::NeedsWebClient),
            account: Some(GoogleAccount { email: "family@example.test".into(), access: GoogleAccess { gmail: true, ..Default::default() }, scopes: None, requested: None }),
            detached: true,
            sign_in: Some(SignIn::Checking),
            choice: GoogleAccess { docs: Access::Write, ..Default::default() },
            services: vec!["drive".into(), "gmail".into()],
            legacy: false,
        };
        connections.set_google(google.clone());
        let sent: Connections = serde_json::from_value(serde_json::to_value(&connections).unwrap()).unwrap();
        assert_eq!(sent.google_status(), google);
    }

    #[test]
    fn a_bots_people_show_the_name_telegram_gave_and_their_id_quietly() {
        let name = |first: &str, last: &str, username: Option<&str>| TelegramName {
            first: first.into(),
            last: last.into(),
            username: username.map(Into::into),
        };
        assert_eq!(name("Zoë", "Kim", Some("zoe_k")).display().as_deref(), Some("Zoë Kim (@zoe_k)"));
        assert_eq!(name("Sam", "", None).display().as_deref(), Some("Sam"));
        assert_eq!(name(" ", "", Some("sam_k")).display().as_deref(), Some("@sam_k"));
        assert_eq!(name("", "", None).display(), None);

        let mut bot = TelegramChannel {
            username: Some("family_bot".into()),
            people: vec!["1789202166".into(), "4242".into(), "sam_k".into()],
            ..TelegramChannel::new(TelegramChannelId::osom_bot(1))
        };
        assert!(bot.has_unnamed_ids());
        bot.names.insert("1789202166".into(), name("Zoë", "Kim", Some("zoe_k")));
        assert_eq!(bot.person("1789202166"), ("Zoë Kim (@zoe_k)".into(), Some("ID 1789202166".into())));
        assert_eq!(bot.person("4242"), ("Telegram ID 4242".into(), None), "an ID Telegram hasn't named");
        assert_eq!(bot.person("@sam_k"), ("@sam_k".into(), None), "a username stays as it is");
        assert!(bot.has_unnamed_ids());
        bot.names.insert("4242".into(), name("", "", Some("four")));
        assert!(!bot.has_unnamed_ids());
    }

    #[test]
    fn a_bots_owner_is_who_connected_it_while_they_can_chat_with_it() {
        let bot = |people: &[&str], by: Option<&str>| TelegramChannel {
            people: people.iter().map(|p| p.to_string()).collect(),
            connected_by: by.map(Into::into),
            ..TelegramChannel::new(TelegramChannelId::osom_bot(1))
        };
        assert_eq!(bot(&["4242", "cgestes"], Some("@CGestes")).owner(), Some("cgestes"), "not whoever sorts first");
        assert_eq!(bot(&["4242", "cgestes"], Some("gone")).owner(), None, "removed since: no one else gets their DM");
        assert_eq!(bot(&["4242"], None).owner(), Some("4242"), "a bot added elsewhere");
        assert_eq!(bot(&[], Some("cgestes")).owner(), None);
        assert_eq!(sending_bot(&[TelegramChannel { unconfirmed: true, ..bot(&["1"], None) }]), None);
    }
}
