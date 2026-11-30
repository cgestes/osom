//! The non-secret part of a space's external connections, shared by the apps and gateway.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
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

impl GoogleAccess {
    pub fn any(self) -> bool {
        self != Self::default()
    }

    /// The OAuth scopes this access asks Google for, by short name
    /// (`drive.readonly`). Without Drive, finding Docs and Sheets needs
    /// Drive's file list.
    pub fn scope_names(self) -> Vec<&'static str> {
        let mut scopes = vec!["userinfo.email"];
        if self.drive != Access::Off {
            scopes.push("drive.readonly");
        } else if self.docs != Access::Off || self.sheets != Access::Off {
            scopes.push("drive.metadata.readonly");
        }
        if self.drive == Access::Write {
            scopes.push("drive.file");
        }
        if self.gmail {
            scopes.push("gmail.readonly");
        }
        for (level, read, write) in [
            (self.docs, "documents.readonly", "documents"),
            (self.sheets, "spreadsheets.readonly", "spreadsheets"),
        ] {
            match level {
                Access::Read => scopes.push(read),
                Access::Write => scopes.push(write),
                Access::Off => {}
            }
        }
        scopes
    }

    /// The full scope URLs to request from Google.
    pub fn scopes(self) -> Vec<String> {
        self.scope_names().into_iter().map(|name| format!("{GOOGLE_SCOPES}{name}")).collect()
    }

    /// The Google Cloud APIs a project turns on for this access, as (name,
    /// service id). Docs and Sheets are found through Drive's file list.
    pub fn apis(self) -> Vec<(&'static str, &'static str)> {
        let mut apis = Vec::new();
        if self.drive != Access::Off || self.docs != Access::Off || self.sheets != Access::Off {
            apis.push(("Google Drive API", "drive.googleapis.com"));
        }
        if self.gmail {
            apis.push(("Gmail API", "gmail.googleapis.com"));
        }
        if self.docs != Access::Off {
            apis.push(("Google Docs API", "docs.googleapis.com"));
        }
        if self.sheets != Access::Off {
            apis.push(("Google Sheets API", "sheets.googleapis.com"));
        }
        apis
    }

    /// Whether every service is at most at `other`'s level: a change from
    /// `other` to `self` only removes access.
    pub fn within(self, other: Self) -> bool {
        fn rank(a: Access) -> u8 {
            match a {
                Access::Off => 0,
                Access::Read => 1,
                Access::Write => 2,
            }
        }
        rank(self.drive) <= rank(other.drive)
            && (!self.gmail || other.gmail)
            && rank(self.docs) <= rank(other.docs)
            && rank(self.sheets) <= rank(other.sheets)
    }

    /// The services where `granted` falls short of `self`, at the level
    /// `self` asked for: what Google declined.
    pub fn declined(self, granted: Self) -> Self {
        let short = |want: Access, got: Access| if want != got { want } else { Access::Off };
        Self {
            drive: short(self.drive, granted.drive),
            gmail: self.gmail && !granted.gmail,
            docs: short(self.docs, granted.docs),
            sheets: short(self.sheets, granted.sheets),
        }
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    /// The Telegram id of a bot added through Osom.
    pub fn osom_bot_id(&self) -> Option<u64> {
        let id = self.alias().strip_prefix(Self::OSOM_BOT)?;
        id.bytes().all(|b| b.is_ascii_digit()).then(|| id.parse().ok()).flatten()
    }

    /// The peer group that lists who may chat with the bot.
    pub fn peer_group(&self) -> String {
        format!("telegram_{}", self.alias())
    }

    /// Where ZeroClaw's config keeps this bot's settings.
    pub fn settings_path(&self) -> String {
        format!("/channels/telegram/{}", self.alias())
    }
}

impl std::fmt::Display for TelegramChannelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<TelegramChannelId> for String {
    fn from(id: TelegramChannelId) -> String {
        id.0
    }
}

impl PartialEq<str> for TelegramChannelId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

/// A bot whose token Telegram verified. Only the public identity leaves the gateway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedBot {
    pub channel: String,
    pub username: String,
}

impl VerifiedBot {
    pub fn is_bot_identity(&self, identity: &str) -> bool {
        let identity = identity.trim().trim_start_matches('@');
        self.username.eq_ignore_ascii_case(identity)
            || TelegramChannelId::parse(&self.channel)
                .and_then(|c| c.osom_bot_id())
                .is_some_and(|id| id.to_string() == identity)
    }
}

/// Where a one-time Start link stands, for the device that asked for it.
/// `person` names the Telegram account that tapped Start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum TelegramClaim {
    Waiting { link: String, expires_in: u64 },
    Connected { channel: String, username: String, person: String },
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
    pub channel: String,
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
            .unwrap_or_else(|| self.channel.clone())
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
    #[test]
    fn a_telegram_channel_id_names_its_alias_peer_group_and_settings() {
        let osom = super::TelegramChannelId::osom_bot(4821);
        assert_eq!(osom.as_str(), "telegram.osom_bot_4821");
        assert_eq!((osom.alias(), osom.osom_bot_id()), ("osom_bot_4821", Some(4821)));
        assert_eq!(osom.peer_group(), "telegram_osom_bot_4821");
        assert_eq!(osom.settings_path(), "/channels/telegram/osom_bot_4821");
        assert_eq!(super::TelegramChannelId::parse("telegram.osom_bot_4821"), Some(osom));

        let home = super::TelegramChannelId::parse("telegram.home").unwrap();
        assert_eq!((home.alias(), home.osom_bot_id()), ("home", None));
        assert_eq!(super::TelegramChannelId::from_alias("home"), home);
        for not_a_bot in ["slack.main", "telegram.", "telegram", "telegramhome"] {
            assert_eq!(super::TelegramChannelId::parse(not_a_bot), None, "{not_a_bot}");
        }
        assert_eq!(super::TelegramChannelId::parse("telegram.osom_bot_12a").unwrap().osom_bot_id(), None);
    }

    use super::*;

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
        for name in everything.scope_names().into_iter().chain(["drive.metadata.readonly", "documents.readonly", "spreadsheets"]) {
            assert!(!google_scope_purpose(name).is_empty(), "{name} has no purpose");
        }
    }
}
