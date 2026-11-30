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

impl GoogleAccess {
    pub fn any(self) -> bool {
        self != Self::default()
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
