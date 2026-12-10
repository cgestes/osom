//! Microsoft 365's services and scopes, through Microsoft Graph: Outlook
//! mail and calendar.
use serde::{Deserialize, Serialize};

use crate::provider::{Access, Account, Permission, ProviderAccess, ProviderStatus, Service, SignIn};

/// What a space's agent may do with each Microsoft service. A service left
/// off isn't written, like [`crate::GoogleAccess`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MicrosoftAccess {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mail: bool,
    #[serde(skip_serializing_if = "Access::is_off")]
    pub calendar: Access,
}

/// A Microsoft Entra app registration, as the gateway's
/// `microsoft_client_file` or a space's settings give it.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct MicrosoftApp {
    /// Its Application (client) ID.
    pub client_id: String,
    /// The Value of one of its client secrets.
    pub client_secret: String,
    /// The directory it signs in to, by ID or domain: any work or school
    /// account's (`organizations`) when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirect_uris: Vec<String>,
}

impl MicrosoftApp {
    /// The registration a space enters in its settings, trimmed, or `None`
    /// until all three fields are filled in.
    pub fn entered(client_id: &str, tenant: &str, client_secret: &str) -> Option<Self> {
        let (client_id, tenant, client_secret) = (client_id.trim(), tenant.trim(), client_secret.trim());
        (!client_id.is_empty() && !tenant.is_empty() && !client_secret.is_empty()).then(|| Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            tenant: Some(tenant.into()),
            redirect_uris: Vec::new(),
        })
    }
}

pub type MicrosoftAccount = Account<MicrosoftAccess>;
pub type MicrosoftSignIn = SignIn<MicrosoftAccess>;
pub type MicrosoftPermission = Permission<MicrosoftAccess>;
pub type MicrosoftStatus = ProviderStatus<MicrosoftAccess>;

/// Where the full name of a Microsoft Graph scope starts.
pub const GRAPH_SCOPES: &str = "https://graph.microsoft.com/";

/// A Microsoft service a space can reach: the one table of them, as
/// [`crate::GoogleService`] is Google's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MicrosoftService {
    Mail,
    Calendar,
}

impl MicrosoftService {
    /// In the order the apps list them.
    pub const ALL: [Self; 2] = [Self::Mail, Self::Calendar];
}

impl Service for MicrosoftService {
    const ACCOUNT: &'static str = "Microsoft account";

    fn key(self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Calendar => "calendar",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Mail => "Outlook mail",
            Self::Calendar => "Outlook calendar",
        }
    }

    /// Mail stays read-only.
    fn most(self) -> Access {
        match self {
            Self::Mail => Access::Read,
            Self::Calendar => Access::Write,
        }
    }

    fn scopes(self, level: Access) -> &'static [&'static str] {
        match (self, level.min(self.most())) {
            (_, Access::Off) => &[],
            (Self::Mail, _) => &["Mail.Read"],
            (Self::Calendar, Access::Read) => &["Calendars.Read"],
            // It reads as well.
            (Self::Calendar, Access::Write) => &["Calendars.ReadWrite"],
        }
    }

    fn change(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Mail => None,
            Self::Calendar => Some((
                "Create and edit events",
                "On your own calendars, deleting included. Only events without guests: Outlook would email them.",
            )),
        }
    }
}

impl ProviderAccess for MicrosoftAccess {
    type Service = MicrosoftService;
    const KEY: &'static str = "microsoft";
    const NAME: &'static str = "Microsoft";
    const SERVICES: &'static [MicrosoftService] = &MicrosoftService::ALL;
    const UNLISTED: &'static [MicrosoftService] = &MicrosoftService::ALL;
    // `offline_access` gives the gateway a refresh token.
    const ACCOUNT_SCOPES: &'static [&'static str] = &["User.Read", "offline_access", "openid", "profile", "email"];
    const SIGN_IN_SCOPES: usize = 2;
    // Entra takes an `http` redirect URI only for `localhost`.
    const LOCALHOST_CALLBACK: bool = true;

    fn level(self, service: MicrosoftService) -> Access {
        match service {
            MicrosoftService::Mail if self.mail => Access::Read,
            MicrosoftService::Mail => Access::Off,
            MicrosoftService::Calendar => self.calendar,
        }
    }

    fn set(&mut self, service: MicrosoftService, level: Access) {
        let level = level.min(service.most());
        match service {
            MicrosoftService::Mail => self.mail = level != Access::Off,
            MicrosoftService::Calendar => self.calendar = level,
        }
    }

    /// Graph's scopes have the full name; OpenID Connect's stay bare.
    fn full_scope(name: &str) -> String {
        match name {
            "offline_access" | "openid" | "profile" | "email" => name.to_owned(),
            _ => format!("{GRAPH_SCOPES}{name}"),
        }
    }

    fn scope_name(scope: &str) -> &str {
        scope.strip_prefix(GRAPH_SCOPES).unwrap_or(scope)
    }

    /// In any case, as Microsoft compares them. `X.ReadWrite` covers
    /// `X.Read`, and a `.Shared` scope (the person's calendars and those
    /// shared with them) covers the same one without it.
    fn scope_covers(granted: &str, needed: &str) -> bool {
        let lower = |scope: &str| Self::scope_name(scope).to_ascii_lowercase();
        let (granted, needed) = (lower(granted), lower(needed));
        let own = granted.strip_suffix(".shared").unwrap_or(&granted);
        [granted.as_str(), own].iter().any(|g| *g == needed || g.replacen(".readwrite", ".read", 1) == needed)
    }

    fn scope_purpose(name: &str) -> &'static str {
        match name.to_ascii_lowercase().as_str() {
            "user.read" => "See which Microsoft account is connected",
            "offline_access" => "Keep access between sign-ins",
            "openid" => "Confirm the account at sign-in",
            "profile" => "See the account's name",
            "email" => "See the account's email address",
            "mail.read" => "Search and read Outlook mail, without sending",
            "calendars.read" => "See your calendars and their events",
            "calendars.readwrite" => "Create, edit and delete events",
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{PermissionGroup, ScopeState};

    #[test]
    fn a_space_enters_its_app_registration_in_three_fields() {
        assert_eq!(MicrosoftApp::entered(" app ", "contoso.onmicrosoft.com", ""), None);
        assert_eq!(MicrosoftApp::entered("app", " ", "secret"), None);
        let app = MicrosoftApp::entered(" app ", " contoso.onmicrosoft.com ", " s3cret ").unwrap();
        assert_eq!(
            serde_json::to_value(&app).unwrap(),
            serde_json::json!({"client_id":"app","client_secret":"s3cret","tenant":"contoso.onmicrosoft.com"})
        );
    }

    #[test]
    fn each_microsoft_service_names_its_graph_scopes() {
        let everything = MicrosoftAccess { mail: true, calendar: Access::Write };
        assert_eq!(everything.scope_names(), ["User.Read", "offline_access", "Mail.Read", "Calendars.ReadWrite"]);
        assert_eq!(
            everything.scopes(),
            ["https://graph.microsoft.com/User.Read", "offline_access", "https://graph.microsoft.com/Mail.Read", "https://graph.microsoft.com/Calendars.ReadWrite"]
        );
        let calendar = MicrosoftAccess { calendar: Access::Read, ..Default::default() };
        assert_eq!(calendar.scope_names(), ["User.Read", "offline_access", "Calendars.Read"]);

        // Mail stays read-only, whatever a caller asks for.
        let mut mail = MicrosoftAccess::default();
        mail.set(MicrosoftService::Mail, Access::Write);
        assert_eq!((mail.mail, mail.level(MicrosoftService::Mail)), (true, Access::Read));
        assert_eq!(MicrosoftService::Calendar.level_label(Access::Write), "Read + edit");
        for service in MicrosoftService::ALL {
            assert_eq!(service.change().is_some(), service.most() == Access::Write, "{service:?}");
        }
        for name in everything.scope_names().into_iter().chain(["Calendars.Read", "openid", "profile", "email"]) {
            assert!(!MicrosoftAccess::scope_purpose(name).is_empty(), "{name} has no purpose");
        }
    }

    #[test]
    fn a_broader_graph_scope_covers_a_narrower_one_in_any_case() {
        assert!(MicrosoftAccess::scope_covers("Calendars.ReadWrite", "Calendars.Read"));
        assert!(MicrosoftAccess::scope_covers("https://graph.microsoft.com/calendars.readwrite", "Calendars.Read"));
        assert!(MicrosoftAccess::scope_covers("Calendars.ReadWrite.Shared", "Calendars.ReadWrite"));
        assert!(MicrosoftAccess::scope_covers("Mail.ReadWrite", "Mail.Read"));
        assert!(!MicrosoftAccess::scope_covers("Calendars.Read", "Calendars.ReadWrite"), "a narrower scope covers no broader one");
        assert!(!MicrosoftAccess::scope_covers("Mail.ReadBasic", "Mail.Read"), "without bodies");

        let all = MicrosoftAccess { mail: true, calendar: Access::Write };
        assert_eq!(all.granted_by(&all.scopes()), all);
        assert_eq!(all.granted_by(&["mail.read", "Calendars.Read"]), MicrosoftAccess { mail: true, calendar: Access::Read });
        assert_eq!(all.granted_by(&["User.Read"]), MicrosoftAccess::default());
    }

    #[test]
    fn a_connected_microsoft_account_lists_what_was_granted_by_service() {
        let account = MicrosoftAccount {
            email: "sam@contoso.example".into(),
            access: MicrosoftAccess { calendar: Access::Read, ..Default::default() },
            // Graph lists its scopes short, with the OpenID ones the sign-in added.
            scopes: Some(["Mail.Read", "Calendars.ReadWrite", "User.Read", "profile", "openid", "email"].map(String::from).into()),
            requested: Some(MicrosoftAccess { mail: true, calendar: Access::Write }),
        };
        let shown: Vec<String> = account
            .permissions()
            .iter()
            .flat_map(|(group, items)| items.iter().map(|p| format!("{}: {} {:?}", group.label(), p.name(), p.state)))
            .collect();
        assert_eq!(
            shown,
            [
                "Outlook mail: Mail.Read Unused",
                "Outlook calendar: Calendars.ReadWrite Granted",
                "Microsoft account: User.Read Granted",
                "Microsoft account: offline_access Declined",
                "Microsoft account: openid Granted",
                "Microsoft account: profile Granted",
                "Microsoft account: email Granted",
            ]
        );
        assert_eq!(MicrosoftAccess::scope_group("offline_access"), PermissionGroup::Account);
        assert_eq!(MicrosoftAccess::scope_group("Mail.Send"), PermissionGroup::Service(MicrosoftService::Mail));
        assert_eq!(MicrosoftAccess::scope_group("Files.Read"), PermissionGroup::Other);
        let declined = account.permissions().into_iter().flat_map(|(_, items)| items).filter(|p| p.state == ScopeState::Declined).count();
        assert_eq!(declined, 1);
    }

    /// An app registration can be granted `User.*` scopes Osom never asks
    /// for, such as an administrator's `User.Read.All`.
    #[test]
    fn only_the_sign_ins_own_scopes_are_the_microsoft_accounts() {
        assert_eq!(MicrosoftAccess::scope_group("https://graph.microsoft.com/user.read"), PermissionGroup::Account);
        assert_eq!(MicrosoftAccess::scope_group("User.ReadWrite.All"), PermissionGroup::Other);
        let calendar = MicrosoftAccess { calendar: Access::Read, ..Default::default() };
        let account = MicrosoftAccount {
            email: "sam@contoso.example".into(),
            access: calendar,
            scopes: Some(["Calendars.Read", "User.Read", "User.Read.All", "offline_access"].map(String::from).into()),
            requested: Some(calendar),
        };
        let state = |name: &str| account.permissions().into_iter().flat_map(|(_, items)| items).find(|p| p.name() == name).map(|p| p.state);
        assert_eq!(state("User.Read"), Some(ScopeState::Granted));
        assert_eq!(state("User.Read.All"), Some(ScopeState::Unused), "not used, though granted");
    }

    #[test]
    fn an_off_microsoft_service_is_left_out() {
        assert_eq!(serde_json::to_value(MicrosoftAccess::default()).unwrap(), serde_json::json!({}));
        let calendar = MicrosoftAccess { calendar: Access::Write, ..Default::default() };
        assert_eq!(serde_json::to_value(calendar).unwrap(), serde_json::json!({"calendar":"write"}));
        assert!(serde_json::from_str::<MicrosoftAccess>(r#"{"onedrive":"read"}"#).is_err(), "an unknown service is refused");
    }
}
