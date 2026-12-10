//! What a space's Google and Microsoft accounts share: how much the agent
//! may do with each of a provider's services, the scopes that asks for, the
//! account a space connected and what the provider granted it. Each
//! provider's own table of services and scopes is in `google` and
//! `microsoft`.
use std::fmt::Debug;
use std::hash::Hash;
use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// How much a space may do with a service, in increasing order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    Off,
    Read,
    Write,
}

impl Access {
    pub(crate) fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// A service a space can reach through its provider, such as Gmail or an
/// Outlook calendar. Each provider's enum of them is its one table: the
/// scopes each level asks for, the agent's tools and the apps' choices all
/// read it.
pub trait Service: Copy + Eq + Ord + Hash + Debug + Send + Sync + 'static {
    /// The label of the provider's account group of permissions.
    const ACCOUNT: &'static str;

    /// Its name in the access the apps and the gateway send, which a
    /// gateway must know to take it.
    fn key(self) -> &'static str;

    fn label(self) -> &'static str;

    /// The most a space may do with it.
    fn most(self) -> Access;

    /// What `level` lets the agent do, in a few words.
    fn level_label(self, level: Access) -> &'static str {
        match level.min(self.most()) {
            Access::Off => "Off",
            Access::Read => "Read",
            Access::Write => "Read + edit",
        }
    }

    /// The scopes `level` asks the provider for, by short name.
    fn scopes(self, level: Access) -> &'static [&'static str];

    /// What changing it lets the agent do, and its limits, as the apps
    /// offer it: `None` for a service that stays read-only.
    fn change(self) -> Option<(&'static str, &'static str)>;
}

/// What a space's agent may do with each of one provider's services. The
/// provider's scopes, as it names them, are its own; how they add up to
/// access is shared.
pub trait ProviderAccess:
    Copy + Eq + Default + Debug + Serialize + DeserializeOwned + Send + Sync + 'static
{
    type Service: Service;

    /// Its name in the gateway's paths: `google`, `microsoft`.
    const KEY: &'static str;
    /// Its name for people.
    const NAME: &'static str;
    /// Its services, in the order the apps list them.
    const SERVICES: &'static [Self::Service];
    /// The services a gateway takes when it doesn't list the ones it knows.
    const UNLISTED: &'static [Self::Service];
    /// The scopes that say which account is connected, in the order they
    /// are listed. Every sign-in asks for the first ones
    /// ([`Self::SIGN_IN_SCOPES`]).
    const ACCOUNT_SCOPES: &'static [&'static str];
    /// How many of [`Self::ACCOUNT_SCOPES`] every sign-in asks for.
    const SIGN_IN_SCOPES: usize;
    /// Its app registrations take a gateway on this machine only by the
    /// name `localhost`, not `127.0.0.1`.
    const LOCALHOST_CALLBACK: bool = false;

    fn level(self, service: Self::Service) -> Access;

    /// Set `service`'s level, at most its `most()`.
    fn set(&mut self, service: Self::Service, level: Access);

    /// A scope's full name, from its short one.
    fn full_scope(name: &str) -> String;

    /// A scope's short name, from its full name or a short one.
    fn scope_name(scope: &str) -> &str;

    /// Whether the scope `granted` allows what `needed` does: the same
    /// scope, or a broader one. By full or short name.
    fn scope_covers(granted: &str, needed: &str) -> bool;

    /// What a scope, by short name, lets the space's agent do, in plain
    /// words: `""` for one Osom does not ask for.
    fn scope_purpose(name: &str) -> &'static str;

    /// Where the provider sends the browser back on a gateway, outside its
    /// API: `/_osom/google/callback`.
    fn callback_path() -> String {
        format!("/_osom/{}/callback", Self::KEY)
    }

    /// `service`'s scopes in the order they are listed: reading first.
    fn service_order(service: Self::Service) -> Vec<&'static str> {
        service.scopes(Access::Read).iter().chain(service.scopes(Access::Write)).copied().collect()
    }

    /// The scopes this access asks the provider for, by short name.
    fn scope_names(self) -> Vec<&'static str> {
        scopes_asked(self)
    }

    /// The part of this access that the scopes the provider `granted`
    /// allow, by full or short name: each service keeps the highest level
    /// its scopes cover.
    fn granted_by<S: AsRef<str>>(self, granted: &[S]) -> Self {
        levels_granted(self, granted)
    }

    fn any(self) -> bool {
        self != Self::default()
    }

    /// The services this access reaches, at least read.
    fn on(self) -> impl Iterator<Item = Self::Service> {
        Self::SERVICES.iter().copied().filter(move |s| self.level(*s) != Access::Off)
    }

    /// The full scope names to ask the provider for.
    fn scopes(self) -> Vec<String> {
        self.scope_names().into_iter().map(Self::full_scope).collect()
    }

    /// Whether every service is at most at `other`'s level: a change from
    /// `other` to `self` only removes access.
    fn within(self, other: Self) -> bool {
        Self::SERVICES.iter().all(|s| self.level(*s) <= other.level(*s))
    }

    /// Each service at the higher of its levels in `self` and `other`.
    fn union(self, other: Self) -> Self {
        let mut both = self;
        for &service in Self::SERVICES {
            both.set(service, self.level(service).max(other.level(service)));
        }
        both
    }

    /// The services where `granted` falls short of `self`, at the level
    /// `self` asked for: what the provider declined.
    fn declined(self, granted: Self) -> Self {
        let mut short = Self::default();
        for &service in Self::SERVICES {
            let want = self.level(service);
            if want != granted.level(service) {
                short.set(service, want);
            }
        }
        short
    }

    /// Where a scope shows: under its service, the account (only
    /// [`Self::ACCOUNT_SCOPES`] themselves), or Other.
    fn scope_group(scope: &str) -> PermissionGroup<Self::Service> {
        let name = Self::scope_name(scope);
        if Self::ACCOUNT_SCOPES.iter().any(|own| own.eq_ignore_ascii_case(name)) {
            return PermissionGroup::Account;
        }
        let first = |name: &str| name.split('.').next().unwrap_or(name).to_ascii_lowercase();
        let word = first(name);
        // The service whose own scopes begin with the same word.
        Self::SERVICES
            .iter()
            .copied()
            .find(|service| service.scopes(service.most()).iter().any(|own| first(own) == word))
            .map_or(PermissionGroup::Other, PermissionGroup::Service)
    }
}

/// What `access` asks the provider for, by short name: the sign-in's
/// account scopes, then each service's at its level, once each.
pub(crate) fn scopes_asked<A: ProviderAccess>(access: A) -> Vec<&'static str> {
    let mut scopes = A::ACCOUNT_SCOPES[..A::SIGN_IN_SCOPES].to_vec();
    for service in access.on() {
        for scope in service.scopes(access.level(service)) {
            if !scopes.contains(scope) {
                scopes.push(scope);
            }
        }
    }
    scopes
}

/// Each service of `access` at the highest level, up to its own, whose
/// scopes `granted` all cover.
pub(crate) fn levels_granted<A: ProviderAccess, S: AsRef<str>>(access: A, granted: &[S]) -> A {
    let has = |name: &str| granted.iter().any(|g| A::scope_covers(g.as_ref(), name));
    let mut got = A::default();
    for &service in A::SERVICES {
        let level = [Access::Write, Access::Read]
            .into_iter()
            .filter(|level| *level <= access.level(service))
            .find(|level| service.scopes(*level).iter().all(|name| has(name)))
            .unwrap_or(Access::Off);
        got.set(service, level);
    }
    got
}

/// Where a scope, by short name, is listed within its group: a service's
/// in [`ProviderAccess::service_order`], the account's in
/// [`ProviderAccess::ACCOUNT_SCOPES`]' order; any other after them.
fn scope_rank<A: ProviderAccess>(name: &str) -> usize {
    let order = match A::scope_group(name) {
        PermissionGroup::Service(service) => A::service_order(service),
        PermissionGroup::Account => A::ACCOUNT_SCOPES.to_vec(),
        PermissionGroup::Other => Vec::new(),
    };
    order.iter().position(|n| n.eq_ignore_ascii_case(name)).unwrap_or(usize::MAX)
}

/// An account a space connected, as the gateway reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound = "A: ProviderAccess")]
pub struct Account<A> {
    pub email: String,
    /// What the space's agent may use: at most what the provider granted.
    pub access: A,
    /// The scopes the provider granted, as it spells them, from the
    /// sign-in or the gateway's last check. Empty when the provider ended
    /// the sign-in; `None` for an account connected before the gateway kept
    /// them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
    /// What the sign-in asked for. `None` before the gateway kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<A>,
}

impl<A: ProviderAccess> Account<A> {
    /// The account's permissions, by service. With the provider's answer:
    /// each scope it granted, then each one the sign-in asked for, or the
    /// space's access needs, that it did not grant. Without it, only the
    /// scopes the space's access uses: the provider granted those, or the
    /// access could not have been saved.
    pub fn permissions(&self) -> Vec<(PermissionGroup<A::Service>, Vec<Permission<A>>)> {
        let used = self.access.scope_names();
        let mut list = Vec::<Permission<A>>::new();
        let mut add = |scope: String, state: ScopeState| {
            if !list.iter().any(|p| p.name().eq_ignore_ascii_case(A::scope_name(&scope))) {
                list.push(Permission::new(scope, state));
            }
        };
        match &self.scopes {
            None => {
                for name in &used {
                    add(A::full_scope(name), ScopeState::Granted);
                }
            }
            Some(granted) => {
                for scope in granted {
                    let name = A::scope_name(scope);
                    let in_use = used.iter().any(|u| A::scope_covers(name, u)) || A::scope_group(name) == PermissionGroup::Account;
                    add(scope.clone(), if in_use { ScopeState::Granted } else { ScopeState::Unused });
                }
                // A scope a broader granted one covers was not declined.
                for name in self.requested.unwrap_or_default().scope_names().into_iter().chain(used.iter().copied()) {
                    if !granted.iter().any(|g| A::scope_covers(g, name)) {
                        add(A::full_scope(name), ScopeState::Declined);
                    }
                }
            }
        }
        list.sort_by_key(|p| (p.group(), scope_rank::<A>(p.name()), p.name().to_owned()));
        let mut groups = Vec::<(PermissionGroup<A::Service>, Vec<Permission<A>>)>::new();
        for permission in list {
            match groups.last_mut() {
                Some((group, items)) if *group == permission.group() => items.push(permission),
                _ => groups.push((permission.group(), vec![permission])),
            }
        }
        groups
    }

    /// The access to sign in with again to get back what the provider did
    /// not grant: what the space uses, plus what the sign-in asked for and
    /// the provider declined. After it ended the sign-in, what the space
    /// uses. `None` when nothing is missing, or its answer is unknown.
    pub fn ask_again(&self) -> Option<A> {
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

/// Where a sign-in started from this device stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case", bound = "A: ProviderAccess")]
pub enum SignIn<A> {
    Waiting {
        url: String,
        access: A,
    },
    Checking,
    /// `account.access` is what the provider granted, which can be less
    /// than `requested` when the person unticked permissions on its screen.
    Ready {
        account: Account<A>,
        ticket: String,
        #[serde(default)]
        requested: A,
    },
    Failed {
        message: String,
    },
}

impl<A: ProviderAccess> SignIn<A> {
    /// The access it asks for: on the provider's consent screen now, or as
    /// a finished sign-in asked it.
    pub fn access(&self) -> Option<A> {
        match self {
            Self::Waiting { access, .. } => Some(*access),
            Self::Ready { requested, account, .. } => Some(asked(*requested, account.access)),
            Self::Checking | Self::Failed { .. } => None,
        }
    }

    /// Whether it is for `access`. One being checked is; one that failed is
    /// not.
    pub fn is_for(&self, access: A) -> bool {
        matches!(self, Self::Checking) || self.access() == Some(access)
    }
}

/// What a finished sign-in asked for. An older gateway does not say, and
/// only reports what was granted.
pub fn asked<A: ProviderAccess>(requested: A, granted: A) -> A {
    if requested.any() { requested } else { granted }
}

/// Where a permission shows in a space's settings: under its service, the
/// connected account, or Other, in that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PermissionGroup<S> {
    Service(S),
    /// Which account is connected.
    Account,
    Other,
}

impl<S: Service> PermissionGroup<S> {
    pub fn label(self) -> &'static str {
        match self {
            Self::Service(service) => service.label(),
            Self::Account => S::ACCOUNT,
            Self::Other => "Other",
        }
    }
}

/// Where one of a connected account's permissions stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeState {
    /// The provider granted it, and the space's access uses it.
    Granted,
    /// The provider granted it, and the space's access leaves it off.
    Unused,
    /// The sign-in asked for it, or the space's access needs it, and the
    /// provider did not grant it.
    Declined,
}

/// One permission (an OAuth scope) of a connected account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission<A> {
    /// As the provider spells it: a full URL, or a bare name such as
    /// `openid`.
    pub scope: String,
    pub state: ScopeState,
    provider: PhantomData<A>,
}

impl<A: ProviderAccess> Permission<A> {
    pub fn new(scope: String, state: ScopeState) -> Self {
        Self { scope, state, provider: PhantomData }
    }

    /// The short name, `gmail.readonly`.
    pub fn name(&self) -> &str {
        A::scope_name(&self.scope)
    }

    pub fn group(&self) -> PermissionGroup<A::Service> {
        A::scope_group(&self.scope)
    }

    /// What it allows, in plain words, or its name for a scope Osom does
    /// not ask for.
    pub fn purpose(&self) -> &str {
        match A::scope_purpose(self.name()) {
            "" => self.name(),
            purpose => purpose,
        }
    }
}

/// What a gateway needs to start a sign-in for the selected space.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientSetup {
    Ready,
    /// The gateway has no client of its own: the space brings one.
    NeedsWebClient,
    InvalidGatewayClient,
    McpDisabled,
}

/// One provider's connection of a space, as the gateway reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound = "A: ProviderAccess")]
pub struct ProviderStatus<A> {
    /// `None` from a gateway too old to say.
    #[serde(default)]
    pub setup: Option<ClientSetup>,
    #[serde(default)]
    pub account: Option<Account<A>>,
    /// A saved account the agent can't use: its client changed, or its
    /// tools were removed from the agent in ZeroClaw.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// This device's sign-in under way.
    #[serde(default)]
    pub sign_in: Option<SignIn<A>>,
    /// What the space chose to use before signing in.
    #[serde(default)]
    pub choice: A,
    /// The services the gateway knows, by [`Service::key`]: names, so an
    /// app ignores one it doesn't know. Empty from a gateway too old to
    /// list them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<String>,
    /// The gateway is from before it said how it is set up, and takes only
    /// the access to start a sign-in. Never sent: the apps tell from an
    /// older gateway's answer.
    #[serde(skip)]
    pub legacy: bool,
}

impl<A: ProviderAccess> ProviderStatus<A> {
    /// The gateway can start a sign-in with its own client.
    pub fn available(&self) -> bool {
        self.setup == Some(ClientSetup::Ready)
    }

    /// The account the agent uses now.
    pub fn connected(&self) -> Option<&Account<A>> {
        self.account.as_ref().filter(|_| !self.detached)
    }

    /// The services the apps may offer: the ones the gateway knows, as it
    /// refuses access to any other.
    pub fn known_services(&self) -> Vec<A::Service> {
        if self.services.is_empty() {
            return A::UNLISTED.to_vec();
        }
        A::SERVICES.iter().copied().filter(|s| self.services.iter().any(|k| k == s.key())).collect()
    }
}
