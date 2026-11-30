//! The non-secret part of a space's external connections, shared by the apps and gateway.
use std::collections::BTreeMap;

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
            || self.channel.strip_prefix("telegram.osom_bot_") == Some(identity)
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
    /// What Telegram calls the numeric `people`, by ID. Telegram tells only
    /// the bot, so the gateway asks while it holds the bot's token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, TelegramName>,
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

impl TelegramChannel {
    pub fn display_name(&self) -> String {
        self.username
            .as_ref()
            .map(|name| format!("@{name}"))
            .unwrap_or_else(|| self.channel.clone())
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
            channel: "telegram.osom_bot_1".into(),
            username: Some("family_bot".into()),
            bot_id: None,
            enabled: true,
            unconfirmed: false,
            people: vec!["1789202166".into(), "4242".into(), "sam_k".into()],
            names: BTreeMap::new(),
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
}
