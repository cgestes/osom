//! What the apps and the gateway share about a space: the names of a space
//! and its agents (`names`), and the non-secret part of its external
//! connections.
use std::collections::BTreeMap;

pub mod names;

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

impl Access {
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// What a space's agent may do with each Google service. A service left
/// off isn't written, so apps and saved grants from before it was added
/// still read the rest.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleAccess {
    #[serde(skip_serializing_if = "Access::is_off")]
    pub drive: Access,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gmail: bool,
    #[serde(skip_serializing_if = "Access::is_off")]
    pub docs: Access,
    #[serde(skip_serializing_if = "Access::is_off")]
    pub sheets: Access,
    #[serde(skip_serializing_if = "Access::is_off")]
    pub calendar: Access,
}

/// Where the full name of a Google OAuth scope starts.
pub const GOOGLE_SCOPES: &str = "https://www.googleapis.com/auth/";

/// Drive's file list, which finds Docs and Sheets when Drive itself is off.
const DRIVE_LIST: &str = "drive.metadata.readonly";

/// A Google service a space can reach. This is the one table of them: the
/// scopes each level asks for, the API a Cloud project turns on, the
/// agent's tools and the apps' choices all read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GoogleService {
    Drive,
    Gmail,
    Docs,
    Sheets,
    Calendar,
}

impl GoogleService {
    /// In the order the apps list them.
    pub const ALL: [Self; 5] = [Self::Drive, Self::Gmail, Self::Docs, Self::Sheets, Self::Calendar];

    /// The services a gateway takes when it doesn't list the ones it knows:
    /// those from before gateways did.
    pub const UNLISTED: [Self; 4] = [Self::Drive, Self::Gmail, Self::Docs, Self::Sheets];

    /// Its name in [`GoogleAccess`], which a gateway must know to take it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Drive => "drive",
            Self::Gmail => "gmail",
            Self::Docs => "docs",
            Self::Sheets => "sheets",
            Self::Calendar => "calendar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Drive => "Google Drive",
            Self::Gmail => "Gmail",
            Self::Docs => "Google Docs",
            Self::Sheets => "Google Sheets",
            Self::Calendar => "Google Calendar",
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
            Self::Calendar => access.calendar,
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
            Self::Calendar => access.calendar = level,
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
            // Listing the calendars takes the read scope; `calendar.events` only reaches events.
            (Self::Calendar, Access::Read) => &["calendar.readonly"],
            (Self::Calendar, Access::Write) => &["calendar.readonly", "calendar.events"],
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
            Self::Calendar => Some(("Create and edit events", "On any calendar this Google account can edit, deleting included. Guests aren’t emailed.")),
        }
    }

    /// The Drive file type of its files, for the services found through
    /// Drive's file list that have one of their own.
    pub fn drive_mime(self) -> Option<&'static str> {
        match self {
            Self::Docs => Some("application/vnd.google-apps.document"),
            Self::Sheets => Some("application/vnd.google-apps.spreadsheet"),
            Self::Drive | Self::Gmail | Self::Calendar => None,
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
            Self::Calendar => ("Google Calendar API", "calendar-json.googleapis.com"),
        }
    }

    /// Its files are found through Drive's file list.
    fn in_drive(self) -> bool {
        self == Self::Drive || self.drive_mime().is_some()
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

    /// The part of this access that the scopes Google `granted` allow, by
    /// full or short name. Each service keeps the highest level its scopes
    /// cover, a broader scope covering a narrower one (`google_scope_covers`);
    /// without Drive, Docs and Sheets also need Drive's file list.
    pub fn granted_by<S: AsRef<str>>(self, granted: &[S]) -> Self {
        let has = |name: &str| granted.iter().any(|g| google_scope_covers(g.as_ref(), name));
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

    /// Each service at the higher of its levels in `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        Self {
            drive: self.drive.max(other.drive),
            gmail: self.gmail || other.gmail,
            docs: self.docs.max(other.docs),
            sheets: self.sheets.max(other.sheets),
            calendar: self.calendar.max(other.calendar),
        }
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
    pub fn permissions(&self) -> Vec<(PermissionGroup, Vec<GooglePermission>)> {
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
                    let in_use = used.iter().any(|u| google_scope_covers(name, u)) || google_scope_group(name) == PermissionGroup::Account;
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
            (p.group(), scope_rank(p.name()), p.name().to_owned())
        });
        let mut groups = Vec::<(PermissionGroup, Vec<GooglePermission>)>::new();
        for permission in list {
            match groups.last_mut() {
                Some((group, items)) if *group == permission.group() => items.push(permission),
                _ => groups.push((permission.group(), vec![permission])),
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
        let declined = requested.declined(requested.granted_by(scopes));
        let lost = self.access.granted_by(scopes) != self.access;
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
        "calendar.readonly" => "See your calendars and their events",
        "calendar.events" => "Create, edit and delete events",
        _ => "",
    }
}

/// Where a scope, by short name, is listed within its group: a service's
/// reading scopes, then Drive's file list for Drive, then its changing
/// ones; the account's in Google's order; any other after them.
fn scope_rank(name: &str) -> usize {
    let order: Vec<&str> = match google_scope_group(name) {
        PermissionGroup::Service(service) => {
            let reading = service.scopes(Access::Read).iter().copied();
            let file_list = (service == GoogleService::Drive).then_some(DRIVE_LIST);
            reading.chain(file_list).chain(service.scopes(Access::Write).iter().copied()).collect()
        }
        PermissionGroup::Account => vec!["userinfo.email", "userinfo.profile", "openid"],
        PermissionGroup::Other => Vec::new(),
    };
    order.iter().position(|n| *n == name).unwrap_or(usize::MAX)
}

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
/// or a broader one: a scope covers the ones its name begins
/// (`documents` covers `documents.readonly`, `calendar` covers
/// `calendar.events`), and `drive.readonly` covers
/// `drive.metadata.readonly`. By full or short name.
pub fn google_scope_covers(granted: &str, needed: &str) -> bool {
    let (granted, needed) = (google_scope_name(granted), google_scope_name(needed));
    granted == needed
        || needed.strip_prefix(granted).is_some_and(|rest| rest.starts_with('.'))
        || (granted, needed) == ("drive.readonly", DRIVE_LIST)
}

/// Where a permission shows in a space's settings: under its service, the
/// connected account, or Other, in that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PermissionGroup {
    Service(GoogleService),
    /// Which account is connected.
    Account,
    Other,
}

impl PermissionGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Service(service) => service.label(),
            Self::Account => "Google account",
            Self::Other => "Other",
        }
    }
}

/// Where a scope shows, by full or short name.
pub fn google_scope_group(scope: &str) -> PermissionGroup {
    let first = |name: &str| name.split('.').next().unwrap_or(name).to_owned();
    let word = first(google_scope_name(scope));
    if matches!(word.as_str(), "userinfo" | "openid") {
        return PermissionGroup::Account;
    }
    // The service whose own scopes begin with the same word.
    GoogleService::ALL
        .into_iter()
        .find(|service| service.scopes(service.most()).iter().any(|own| first(own) == word))
        .map_or(PermissionGroup::Other, PermissionGroup::Service)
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
    pub fn group(&self) -> PermissionGroup {
        google_scope_group(&self.scope)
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
    /// The Google services the gateway knows, by [`GoogleService::key`]:
    /// names, so an app ignores one it doesn't know. Empty from a gateway
    /// too old to list them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub google_services: Vec<String>,
    /// Why ZeroClaw's Telegram and Slack channels may still have an agent's
    /// earlier tools: the gateway couldn't restart them after a change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels_outdated: Option<String>,
}

impl Connections {
    /// The Google services the apps may offer: the ones the gateway knows,
    /// as it refuses access to any other.
    pub fn known_google_services(&self) -> Vec<GoogleService> {
        if self.google_services.is_empty() {
            return GoogleService::UNLISTED.to_vec();
        }
        GoogleService::ALL.into_iter().filter(|s| self.google_services.iter().any(|k| k == s.key())).collect()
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
            assert_eq!((google_scope_group(scope), google_scope_name(scope)), (group, name), "{scope}");
        }
        let permission = |scope: &str| GooglePermission { scope: scope.into(), state: ScopeState::Granted };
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
            service.set(&mut access, Access::Read);
            assert!(serde_json::to_value(access).unwrap().get(service.key()).is_some(), "{service:?} is `{}` in GoogleAccess", service.key());
        }
        let older: Connections = serde_json::from_str(r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null}"#).unwrap();
        assert_eq!(older.known_google_services(), GoogleService::UNLISTED, "a gateway that doesn't list them knows the first four");
        let newer: Connections =
            serde_json::from_str(r#"{"telegram":[],"choices":{},"google_available":true,"google":null,"sign_in":null,"google_services":["sheets","photos","calendar","drive"]}"#).unwrap();
        assert_eq!(newer.known_google_services(), [GoogleService::Drive, GoogleService::Sheets, GoogleService::Calendar], "in the apps' order, without one this app doesn't know");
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
