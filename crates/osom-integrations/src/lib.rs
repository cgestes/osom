//! What the apps and the gateway share about a space: the names of a space
//! and its agents (`names`), and the non-secret part of its external
//! connections.
use std::collections::BTreeMap;

pub mod names;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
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

    /// The part of this access that the scopes Google `granted` allow, by
    /// full or short name. Each service keeps the highest level its scopes
    /// cover, a broader scope covering a narrower one; without Drive,
    /// finding documents and spreadsheets also needs Drive's file list.
    pub fn granted<S: AsRef<str>>(self, granted: &[S]) -> Self {
        let has = |name: &str| granted.iter().any(|g| google_scope_covers(g.as_ref(), name));
        let level = |want: Access, read: &[&str], write: &[&str]| match want {
            Access::Write if write.iter().all(|s| has(s)) => Access::Write,
            Access::Write | Access::Read if read.iter().all(|s| has(s)) => Access::Read,
            _ => Access::Off,
        };
        let mut got = Self {
            drive: level(self.drive, &["drive.readonly"], &["drive.readonly", "drive.file"]),
            gmail: self.gmail && has("gmail.readonly"),
            docs: level(self.docs, &["documents.readonly"], &["documents"]),
            sheets: level(self.sheets, &["spreadsheets.readonly"], &["spreadsheets"]),
        };
        if got.drive == Access::Off && !has("drive.metadata.readonly") {
            got.docs = Access::Off;
            got.sheets = Access::Off;
        }
        got
    }

    /// Each service at the higher of its levels in `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        Self {
            drive: self.drive.max(other.drive),
            gmail: self.gmail || other.gmail,
            docs: self.docs.max(other.docs),
            sheets: self.sheets.max(other.sheets),
        }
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
    /// What the space's agent may use: at most what Google granted.
    pub access: GoogleAccess,
    /// The OAuth scopes Google granted, as it spells them, from the sign-in
    /// or the gateway's last check with Google. Empty when Google ended the
    /// sign-in; `None` for an account connected before the gateway kept them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
    /// What the sign-in asked Google for. `None` before the gateway kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<GoogleAccess>,
}

impl GoogleAccount {
    /// The account's permissions, by service. With Google's answer: each
    /// scope it granted, then each one the sign-in asked for, or the
    /// space's access needs, that it did not grant. Without it, only the
    /// scopes the space's access uses: Google granted those, or the access
    /// could not have been saved.
    pub fn permissions(&self) -> Vec<(GoogleService, Vec<GooglePermission>)> {
        let used = self.access.scope_names();
        let mut list = Vec::<GooglePermission>::new();
        let mut add = |scope: String, state: ScopeState| {
            if !list.iter().any(|p| p.name() == google_scope_name(&scope)) {
                list.push(GooglePermission { scope, state });
            }
        };
        match &self.scopes {
            None => {
                for name in &used {
                    add(format!("{GOOGLE_SCOPES}{name}"), ScopeState::Granted);
                }
            }
            Some(granted) => {
                for scope in granted {
                    let name = google_scope_name(scope);
                    let in_use = used.iter().any(|u| google_scope_covers(name, u)) || google_scope_service(name) == GoogleService::Account;
                    add(scope.clone(), if in_use { ScopeState::Granted } else { ScopeState::Unused });
                }
                // A scope a broader granted one covers was not declined.
                for name in self.requested.unwrap_or_default().scope_names().into_iter().chain(used.iter().copied()) {
                    if !granted.iter().any(|g| google_scope_covers(g, name)) {
                        add(format!("{GOOGLE_SCOPES}{name}"), ScopeState::Declined);
                    }
                }
            }
        }
        list.sort_by_key(|p| {
            let rank = SCOPE_ORDER.iter().position(|n| *n == p.name()).unwrap_or(SCOPE_ORDER.len());
            (p.service(), rank, p.name().to_owned())
        });
        let mut groups = Vec::<(GoogleService, Vec<GooglePermission>)>::new();
        for permission in list {
            match groups.last_mut() {
                Some((service, items)) if *service == permission.service() => items.push(permission),
                _ => groups.push((permission.service(), vec![permission])),
            }
        }
        groups
    }

    /// The access to sign in with again to get back what Google did not
    /// grant: what the space uses, plus what the sign-in asked for and
    /// Google declined. After Google ended the sign-in, what the space uses.
    /// `None` when nothing is missing, or Google's answer is unknown.
    pub fn ask_again(&self) -> Option<GoogleAccess> {
        let scopes = self.scopes.as_ref()?;
        if scopes.is_empty() {
            return Some(self.access);
        }
        let requested = self.requested.unwrap_or_default();
        let declined = requested.declined(requested.granted(scopes));
        let lost = self.access.granted(scopes) != self.access;
        (declined.any() || lost).then(|| self.access.union(declined))
    }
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
        "userinfo.profile" => "See the account's name and picture",
        "openid" => "Confirm the account at sign-in",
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

/// The order permissions are listed in within a service: reading before
/// changing.
const SCOPE_ORDER: [&str; 11] = [
    "drive.readonly",
    "drive.metadata.readonly",
    "drive.file",
    "gmail.readonly",
    "documents.readonly",
    "documents",
    "spreadsheets.readonly",
    "spreadsheets",
    "userinfo.email",
    "userinfo.profile",
    "openid",
];

/// A scope's short name (`drive.readonly`), from Google's full name or a
/// short one. `email` and `profile` are Google's shorthands for the
/// userinfo scopes.
pub fn google_scope_name(scope: &str) -> &str {
    match scope.strip_prefix(GOOGLE_SCOPES).unwrap_or(scope) {
        "email" => "userinfo.email",
        "profile" => "userinfo.profile",
        name => name,
    }
}

/// Whether the scope `granted` allows what `needed` does: the same scope,
/// or a broader one of the same service (`documents` covers
/// `documents.readonly`, `drive.readonly` covers `drive.metadata.readonly`).
/// By full or short name.
pub fn google_scope_covers(granted: &str, needed: &str) -> bool {
    let (granted, needed) = (google_scope_name(granted), google_scope_name(needed));
    granted == needed
        || matches!(
            (granted, needed),
            ("documents", "documents.readonly")
                | ("spreadsheets", "spreadsheets.readonly")
                | ("drive.readonly", "drive.metadata.readonly")
                | ("drive", "drive.readonly" | "drive.file" | "drive.metadata.readonly")
        )
}

/// The Google service a permission belongs to, in the order a space's
/// settings list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GoogleService {
    Drive,
    Gmail,
    Docs,
    Sheets,
    /// Which account is connected.
    Account,
    Other,
}

impl GoogleService {
    pub fn label(self) -> &'static str {
        match self {
            Self::Drive => "Google Drive",
            Self::Gmail => "Gmail",
            Self::Docs => "Google Docs",
            Self::Sheets => "Google Sheets",
            Self::Account => "Google account",
            Self::Other => "Other",
        }
    }
}

/// The service of a scope, by full or short name.
pub fn google_scope_service(scope: &str) -> GoogleService {
    let name = google_scope_name(scope);
    match name.split('.').next().unwrap_or(name) {
        "drive" => GoogleService::Drive,
        "gmail" => GoogleService::Gmail,
        "documents" => GoogleService::Docs,
        "spreadsheets" => GoogleService::Sheets,
        "userinfo" | "openid" => GoogleService::Account,
        _ => GoogleService::Other,
    }
}

/// Where one of a connected account's Google permissions stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeState {
    /// Google granted it, and the space's access uses it.
    Granted,
    /// Google granted it, and the space's access leaves it off.
    Unused,
    /// The sign-in asked for it, or the space's access needs it, and Google
    /// did not grant it.
    Declined,
}

/// One Google permission (an OAuth scope) of a connected account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GooglePermission {
    /// As Google spells it: a full URL, or a bare name such as `openid`.
    pub scope: String,
    pub state: ScopeState,
}

impl GooglePermission {
    /// The short name, `gmail.readonly`.
    pub fn name(&self) -> &str {
        google_scope_name(&self.scope)
    }
    pub fn service(&self) -> GoogleService {
        google_scope_service(&self.scope)
    }
    /// What it allows, in plain words, or its name for a scope Osom does
    /// not ask for.
    pub fn purpose(&self) -> &str {
        match google_scope_purpose(self.name()) {
            "" => self.name(),
            purpose => purpose,
        }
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
            || self.channel.strip_prefix(OSOM_BOT) == Some(identity)
    }
}

/// How the channel key of a bot Osom added starts: `telegram.osom_bot_<bot id>`.
const OSOM_BOT: &str = "telegram.osom_bot_";

/// The channel key Osom gives the bot with this id.
pub fn osom_bot_channel(bot_id: u64) -> String {
    format!("{OSOM_BOT}{bot_id}")
}

/// The bot id in the channel key of a bot Osom added; `None` for any other
/// channel.
pub fn osom_bot_id(channel: &str) -> Option<u64> {
    channel.strip_prefix(OSOM_BOT)?.parse().ok()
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
    /// the bot, so the gateway asks with the bot's token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, TelegramName>,
    /// The gateway can read the bot's token in ZeroClaw's config, so it asks
    /// Telegram as the bot without being given the token. Otherwise asking
    /// takes the token pasted; an older gateway never says it can.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub token_readable: bool,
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
        for (scope, service, name) in [
            ("https://www.googleapis.com/auth/gmail.readonly", Gmail, "gmail.readonly"),
            ("drive.file", Drive, "drive.file"),
            ("https://www.googleapis.com/auth/drive.metadata.readonly", Drive, "drive.metadata.readonly"),
            ("https://www.googleapis.com/auth/documents", Docs, "documents"),
            ("https://www.googleapis.com/auth/spreadsheets.readonly", Sheets, "spreadsheets.readonly"),
            ("email", Account, "userinfo.email"),
            ("openid", Account, "openid"),
            ("https://www.googleapis.com/auth/calendar.readonly", Other, "calendar.readonly"),
        ] {
            assert_eq!((google_scope_service(scope), google_scope_name(scope)), (service, name), "{scope}");
        }
        let permission = |scope: &str| GooglePermission { scope: scope.into(), state: ScopeState::Granted };
        assert_eq!(permission("https://www.googleapis.com/auth/gmail.readonly").purpose(), "Search and read Gmail, without sending");
        assert_eq!(permission("https://www.googleapis.com/auth/calendar.readonly").purpose(), "calendar.readonly", "an unknown scope shows its name");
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
        assert_eq!(narrowed.access.granted(narrowed.scopes.as_ref().unwrap()), narrowed.access, "nothing was lost");
        assert_eq!(narrowed.ask_again(), None, "nothing to ask Google for");
        assert!(shown(&narrowed).iter().all(|line| !line.ends_with("Declined")), "{:?}", shown(&narrowed));
        assert!(shown(&narrowed).contains(&"Google Docs: documents Granted".to_string()), "{:?}", shown(&narrowed));
        assert!(google_scope_covers("https://www.googleapis.com/auth/documents", "documents.readonly"));
        assert!(!google_scope_covers("documents.readonly", "documents"), "a narrower scope covers no broader one");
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
        assert_eq!(services, [GoogleService::Drive, GoogleService::Gmail, GoogleService::Docs, GoogleService::Account], "one group per service");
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

        let ended = GoogleAccount { scopes: Some(vec![]), ..account };
        assert!(shown(&ended).iter().all(|line| line.ends_with("Declined")));
        assert_eq!(ended.ask_again(), Some(ended.access), "after Google ends a sign-in, sign in again with what the space uses");
    }

    #[test]
    fn each_service_keeps_the_level_its_granted_scopes_allow() {
        let all = GoogleAccess { drive: Access::Write, gmail: true, docs: Access::Read, sheets: Access::Write };
        assert_eq!(all.granted(&all.scopes()), all);
        let read_only = GoogleAccess { drive: Access::Read, sheets: Access::Read, ..Default::default() };
        assert_eq!(all.granted(&read_only.scopes()), read_only, "a service granted only its read scope keeps read access");
        assert_eq!(all.granted(&["drive.readonly", "spreadsheets.readonly"]), read_only, "short names count too");
        let docs = GoogleAccess { docs: Access::Read, ..Default::default() };
        assert_eq!(docs.granted(&[format!("{GOOGLE_SCOPES}documents.readonly")]), GoogleAccess::default(), "without Drive, documents are found through Drive's file list");
        assert_eq!(docs.granted(&docs.scopes()), docs);
        assert_eq!(docs.union(GoogleAccess { docs: Access::Write, gmail: true, ..Default::default() }), GoogleAccess { docs: Access::Write, gmail: true, ..Default::default() });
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
            token_readable: false,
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
