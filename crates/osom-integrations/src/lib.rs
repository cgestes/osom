//! The non-secret part of a space's external connections, shared by the apps and gateway.
use serde::{Deserialize, Serialize};

/// How much a space may do with a Google service, in increasing order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    Off,
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleAccess {
    pub drive: Access,
    pub gmail: bool,
    pub docs: Access,
    pub sheets: Access,
}

/// Where the full name of a Google OAuth scope starts.
pub const GOOGLE_SCOPES: &str = "https://www.googleapis.com/auth/";

/// Drive's file list, which finds Docs and Sheets when Drive itself is off.
const DRIVE_LIST: &str = "drive.metadata.readonly";

/// A Google service a space can reach. This is the one table of them: the
/// scopes each level asks for, the API a Cloud project turns on, the
/// agent's tools and the apps' choices all read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GoogleService {
    Drive,
    Gmail,
    Docs,
    Sheets,
}

impl GoogleService {
    /// In the order the apps list them.
    pub const ALL: [Self; 4] = [Self::Drive, Self::Gmail, Self::Docs, Self::Sheets];

    pub fn label(self) -> &'static str {
        match self {
            Self::Drive => "Google Drive",
            Self::Gmail => "Gmail",
            Self::Docs => "Google Docs",
            Self::Sheets => "Google Sheets",
        }
    }

    /// The most a space may do with it: Gmail stays read-only.
    pub fn most(self) -> Access {
        match self {
            Self::Gmail => Access::Read,
            _ => Access::Write,
        }
    }

    /// What `level` lets the agent do, in a few words.
    pub fn level_label(self, level: Access) -> &'static str {
        match (self, level.min(self.most())) {
            (_, Access::Off) => "Off",
            (_, Access::Read) => "Read",
            (Self::Drive, Access::Write) => "Read + upload",
            (_, Access::Write) => "Read + edit",
        }
    }

    pub fn level(self, access: GoogleAccess) -> Access {
        match self {
            Self::Drive => access.drive,
            Self::Gmail if access.gmail => Access::Read,
            Self::Gmail => Access::Off,
            Self::Docs => access.docs,
            Self::Sheets => access.sheets,
        }
    }

    /// Set its level, at most `most()`.
    pub fn set(self, access: &mut GoogleAccess, level: Access) {
        let level = level.min(self.most());
        match self {
            Self::Drive => access.drive = level,
            Self::Gmail => access.gmail = level != Access::Off,
            Self::Docs => access.docs = level,
            Self::Sheets => access.sheets = level,
        }
    }

    /// The OAuth scopes `level` asks Google for, by short name.
    pub fn scopes(self, level: Access) -> &'static [&'static str] {
        match (self, level.min(self.most())) {
            (_, Access::Off) => &[],
            (Self::Drive, Access::Read) => &["drive.readonly"],
            (Self::Drive, Access::Write) => &["drive.readonly", "drive.file"],
            (Self::Gmail, _) => &["gmail.readonly"],
            (Self::Docs, Access::Read) => &["documents.readonly"],
            (Self::Docs, Access::Write) => &["documents"],
            (Self::Sheets, Access::Read) => &["spreadsheets.readonly"],
            (Self::Sheets, Access::Write) => &["spreadsheets"],
        }
    }

    /// What changing it lets the agent do, and its limits, as the apps
    /// offer it: `None` for a service that stays read-only.
    pub fn change(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Drive => Some(("Upload files to Drive", "Adds files from this space. It can’t change or delete your other files.")),
            Self::Gmail => None,
            Self::Docs => Some(("Create and edit Docs", "Any document this Google account can edit.")),
            Self::Sheets => Some(("Create and edit Sheets", "Any spreadsheet this Google account can edit.")),
        }
    }

    /// The Drive file type of its files, for the services found through
    /// Drive's file list that have one of their own.
    pub fn drive_mime(self) -> Option<&'static str> {
        match self {
            Self::Docs => Some("application/vnd.google-apps.document"),
            Self::Sheets => Some("application/vnd.google-apps.spreadsheet"),
            Self::Drive | Self::Gmail => None,
        }
    }

    /// The service whose files have the Drive file type `mime`, if any.
    pub fn of_drive_mime(mime: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.drive_mime() == Some(mime))
    }

    /// Its Google Cloud API, as (name, service id).
    pub fn api(self) -> (&'static str, &'static str) {
        match self {
            Self::Drive => ("Google Drive API", "drive.googleapis.com"),
            Self::Gmail => ("Gmail API", "gmail.googleapis.com"),
            Self::Docs => ("Google Docs API", "docs.googleapis.com"),
            Self::Sheets => ("Google Sheets API", "sheets.googleapis.com"),
        }
    }

    /// Its files are found through Drive's file list.
    fn in_drive(self) -> bool {
        self != Self::Gmail
    }
}

impl GoogleAccess {
    pub fn any(self) -> bool {
        self != Self::default()
    }

    /// The services this access reaches, at least read.
    fn on(self) -> impl Iterator<Item = GoogleService> {
        GoogleService::ALL.into_iter().filter(move |s| s.level(self) != Access::Off)
    }

    /// Whether the agent needs Drive's file list, to find files at all.
    fn finds_files(self) -> bool {
        self.on().any(GoogleService::in_drive)
    }

    /// The OAuth scopes this access asks Google for, by short name
    /// (`drive.readonly`). Without Drive, finding Docs and Sheets needs
    /// Drive's file list.
    pub fn scope_names(self) -> Vec<&'static str> {
        let mut scopes = vec!["userinfo.email"];
        if self.drive == Access::Off && self.finds_files() {
            scopes.push(DRIVE_LIST);
        }
        scopes.extend(GoogleService::ALL.into_iter().flat_map(|s| s.scopes(s.level(self))));
        scopes
    }

    /// The full scope URLs to request from Google.
    pub fn scopes(self) -> Vec<String> {
        self.scope_names().into_iter().map(|name| format!("{GOOGLE_SCOPES}{name}")).collect()
    }

    /// The Google Cloud APIs a project turns on for this access, as (name,
    /// service id). Docs and Sheets are found through Drive's file list.
    pub fn apis(self) -> Vec<(&'static str, &'static str)> {
        let drive = self.finds_files().then(|| GoogleService::Drive.api());
        drive.into_iter().chain(self.on().filter(|s| *s != GoogleService::Drive).map(GoogleService::api)).collect()
    }

    /// The part of this access that the scopes Google `granted` (full
    /// URLs) allow. Each service keeps the highest level its own scopes
    /// cover; without Drive, Docs and Sheets also need Drive's file list.
    pub fn granted_by(self, granted: &[&str]) -> Self {
        let has = |name: &str| granted.iter().any(|g| g.strip_prefix(GOOGLE_SCOPES) == Some(name));
        let mut got = Self::default();
        for service in GoogleService::ALL {
            let level = [Access::Write, Access::Read]
                .into_iter()
                .filter(|level| *level <= service.level(self))
                .find(|level| service.scopes(*level).iter().all(|name| has(name)))
                .unwrap_or(Access::Off);
            service.set(&mut got, level);
        }
        if got.drive == Access::Off && !has(DRIVE_LIST) {
            for service in GoogleService::ALL.into_iter().filter(|s| s.in_drive()) {
                service.set(&mut got, Access::Off);
            }
        }
        got
    }

    /// Whether every service is at most at `other`'s level: a change from
    /// `other` to `self` only removes access.
    pub fn within(self, other: Self) -> bool {
        GoogleService::ALL.into_iter().all(|s| s.level(self) <= s.level(other))
    }

    /// The services where `granted` falls short of `self`, at the level
    /// `self` asked for: what Google declined.
    pub fn declined(self, granted: Self) -> Self {
        let mut short = Self::default();
        for service in GoogleService::ALL {
            let want = service.level(self);
            if want != service.level(granted) {
                service.set(&mut short, want);
            }
        }
        short
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GoogleAccount {
    pub email: String,
    pub access: GoogleAccess,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum GoogleSignIn {
    Waiting {
        url: String,
        access: GoogleAccess,
    },
    Checking,
    /// `account.access` is what Google granted, which can be less than
    /// `requested` when the person unticked permissions on its screen.
    Ready {
        account: GoogleAccount,
        ticket: String,
        #[serde(default)]
        requested: GoogleAccess,
    },
    Failed {
        message: String,
    },
}

/// What a Google scope, by short name, lets the space's agent do.
pub fn google_scope_purpose(name: &str) -> &'static str {
    match name {
        "userinfo.email" => "See which Google account is connected",
        "drive.readonly" => "Search and read Drive files",
        "drive.metadata.readonly" => "Find Docs and Sheets by name",
        "drive.file" => "Upload files from the space, and change only those",
        "gmail.readonly" => "Search and read Gmail, without sending",
        "documents.readonly" => "Read Docs",
        "documents" => "Create and edit Docs",
        "spreadsheets.readonly" => "Read Sheets",
        "spreadsheets" => "Create and edit Sheets",
        _ => "",
    }
}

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
}

/// How to name one of a bot's people: `@name`, or a numeric user ID.
pub fn telegram_person(identity: &str) -> String {
    let identity = identity.trim().trim_start_matches('@');
    if !identity.is_empty() && identity.bytes().all(|b| b.is_ascii_digit()) {
        format!("Telegram ID {identity}")
    } else {
        format!("@{identity}")
    }
}

impl TelegramChannel {
    pub fn display_name(&self) -> String {
        self.username
            .as_ref()
            .map(|name| format!("@{name}"))
            .unwrap_or_else(|| self.channel.to_string())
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

/// What this gateway needs to start consent for the selected space.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoogleSetup {
    Ready,
    NeedsWebClient,
    InvalidGatewayClient,
    McpDisabled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connections {
    pub telegram: Vec<TelegramChannel>,
    pub choices: ConnectionChoices,
    pub google_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_setup: Option<GoogleSetup>,
    #[serde(default)]
    pub google_detached: bool,
    pub google: Option<GoogleAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_gmail: Option<GatewayGmail>,
    pub sign_in: Option<GoogleSignIn>,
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
    }

    #[test]
    fn each_google_service_names_its_scopes_and_apis() {
        let everything = GoogleAccess { drive: Access::Write, gmail: true, docs: Access::Write, sheets: Access::Read };
        assert_eq!(
            everything.scope_names(),
            ["userinfo.email", "drive.readonly", "drive.file", "gmail.readonly", "documents", "spreadsheets.readonly"]
        );
        assert_eq!(everything.scopes()[0], "https://www.googleapis.com/auth/userinfo.email");
        assert_eq!(everything.apis().len(), 4);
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
        GoogleService::Gmail.set(&mut gmail, Access::Write);
        assert_eq!((gmail.gmail, GoogleService::Gmail.level(gmail)), (true, Access::Read));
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
            assert!(!google_scope_purpose(name).is_empty(), "{name} has no purpose");
        }
    }
}
