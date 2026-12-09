//! Google's services and scopes: Drive, Gmail, Docs, Sheets and Calendar.
use serde::{Deserialize, Serialize};

use crate::provider::{Access, Account, Permission, ProviderAccess, Service, SignIn, levels_granted, scopes_asked};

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

pub type GoogleAccount = Account<GoogleAccess>;
pub type GoogleSignIn = SignIn<GoogleAccess>;
pub type GooglePermission = Permission<GoogleAccess>;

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

impl Service for GoogleService {
    const ACCOUNT: &'static str = "Google account";

    fn key(self) -> &'static str {
        match self {
            Self::Drive => "drive",
            Self::Gmail => "gmail",
            Self::Docs => "docs",
            Self::Sheets => "sheets",
            Self::Calendar => "calendar",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Drive => "Google Drive",
            Self::Gmail => "Gmail",
            Self::Docs => "Google Docs",
            Self::Sheets => "Google Sheets",
            Self::Calendar => "Google Calendar",
        }
    }

    /// Gmail stays read-only.
    fn most(self) -> Access {
        match self {
            Self::Gmail => Access::Read,
            _ => Access::Write,
        }
    }

    fn level_label(self, level: Access) -> &'static str {
        match (self, level.min(self.most())) {
            (_, Access::Off) => "Off",
            (_, Access::Read) => "Read",
            (Self::Drive, Access::Write) => "Read + upload",
            (_, Access::Write) => "Read + edit",
        }
    }

    fn scopes(self, level: Access) -> &'static [&'static str] {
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

    fn change(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Drive => Some(("Upload files to Drive", "Adds files from this space. It can’t change or delete your other files.")),
            Self::Gmail => None,
            Self::Docs => Some(("Create and edit Docs", "Any document this Google account can edit.")),
            Self::Sheets => Some(("Create and edit Sheets", "Any spreadsheet this Google account can edit.")),
            Self::Calendar => Some(("Create and edit events", "On any calendar this Google account can edit, deleting included. Guests aren’t emailed.")),
        }
    }
}

impl GoogleService {
    /// In the order the apps list them.
    pub const ALL: [Self; 5] = [Self::Drive, Self::Gmail, Self::Docs, Self::Sheets, Self::Calendar];

    /// The services a gateway takes when it doesn't list the ones it knows:
    /// those from before gateways did.
    pub const UNLISTED: [Self; 4] = [Self::Drive, Self::Gmail, Self::Docs, Self::Sheets];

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

impl ProviderAccess for GoogleAccess {
    type Service = GoogleService;
    const KEY: &'static str = "google";
    const NAME: &'static str = "Google";
    const SERVICES: &'static [GoogleService] = &GoogleService::ALL;
    const UNLISTED: &'static [GoogleService] = &GoogleService::UNLISTED;
    const ACCOUNT_SCOPES: &'static [&'static str] = &["userinfo.email", "userinfo.profile", "openid"];
    const SIGN_IN_SCOPES: usize = 1;

    fn level(self, service: GoogleService) -> Access {
        match service {
            GoogleService::Drive => self.drive,
            GoogleService::Gmail if self.gmail => Access::Read,
            GoogleService::Gmail => Access::Off,
            GoogleService::Docs => self.docs,
            GoogleService::Sheets => self.sheets,
            GoogleService::Calendar => self.calendar,
        }
    }

    fn set(&mut self, service: GoogleService, level: Access) {
        let level = level.min(service.most());
        match service {
            GoogleService::Drive => self.drive = level,
            GoogleService::Gmail => self.gmail = level != Access::Off,
            GoogleService::Docs => self.docs = level,
            GoogleService::Sheets => self.sheets = level,
            GoogleService::Calendar => self.calendar = level,
        }
    }

    fn full_scope(name: &str) -> String {
        match name {
            "openid" => name.to_owned(),
            _ => format!("{GOOGLE_SCOPES}{name}"),
        }
    }

    /// `email` and `profile` are Google's shorthands for the userinfo
    /// scopes.
    fn scope_name(scope: &str) -> &str {
        match scope.strip_prefix(GOOGLE_SCOPES).unwrap_or(scope) {
            "email" => "userinfo.email",
            "profile" => "userinfo.profile",
            name => name,
        }
    }

    /// A scope covers the ones its name begins (`documents` covers
    /// `documents.readonly`, `calendar` covers `calendar.events`), and
    /// `drive.readonly` covers `drive.metadata.readonly`.
    fn scope_covers(granted: &str, needed: &str) -> bool {
        let (granted, needed) = (Self::scope_name(granted), Self::scope_name(needed));
        granted == needed
            || needed.strip_prefix(granted).is_some_and(|rest| rest.starts_with('.'))
            || (granted, needed) == ("drive.readonly", DRIVE_LIST)
    }

    fn scope_purpose(name: &str) -> &'static str {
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

    /// Drive's file list sits between Drive's reading and changing scopes.
    fn service_order(service: GoogleService) -> Vec<&'static str> {
        let reading = service.scopes(Access::Read).iter().copied();
        let file_list = (service == GoogleService::Drive).then_some(DRIVE_LIST);
        reading.chain(file_list).chain(service.scopes(Access::Write).iter().copied()).collect()
    }

    /// Without Drive, finding Docs and Sheets needs Drive's file list.
    fn scope_names(self) -> Vec<&'static str> {
        let mut scopes = scopes_asked(self);
        if self.drive == Access::Off && self.finds_files() {
            scopes.insert(Self::SIGN_IN_SCOPES, DRIVE_LIST);
        }
        scopes
    }

    /// A broader scope covers a narrower one (`scope_covers`); without
    /// Drive, Docs and Sheets also need Drive's file list.
    fn granted_by<S: AsRef<str>>(self, granted: &[S]) -> Self {
        let mut got = levels_granted(self, granted);
        if got.drive == Access::Off && !granted.iter().any(|g| Self::scope_covers(g.as_ref(), DRIVE_LIST)) {
            for service in GoogleService::ALL.into_iter().filter(|s| s.in_drive()) {
                got.set(service, Access::Off);
            }
        }
        got
    }
}

impl GoogleAccess {
    /// Whether the agent needs Drive's file list, to find files at all.
    fn finds_files(self) -> bool {
        self.on().any(GoogleService::in_drive)
    }

    /// The Google Cloud APIs a project turns on for this access, as (name,
    /// service id). Docs and Sheets are found through Drive's file list.
    pub fn apis(self) -> Vec<(&'static str, &'static str)> {
        let drive = self.finds_files().then(|| GoogleService::Drive.api());
        drive.into_iter().chain(self.on().filter(|s| *s != GoogleService::Drive).map(GoogleService::api)).collect()
    }
}
