//! Signing a space in with Microsoft 365: an app registration in Microsoft
//! Entra, Microsoft's consent page for the account's directory, and Graph's
//! `/me` for the account's address. Microsoft gives a new refresh token on
//! each renewal (`Provider::ROTATES`).
use super::{Integrations, email_address};
use super::oauth::{ClientConfig, Flows, Provider};
use crate::config::ServerConfig;
use osom_integrations::{MicrosoftAccess, MicrosoftApp};
use reqwest::Url;
use serde_json::Value;
use std::path::PathBuf;

/// The directory work and school accounts sign in from when the app
/// registration doesn't name its own.
const ANY_ORGANIZATION: &str = "organizations";

/// Whether `tenant` names a directory as Microsoft's sign-in URLs take it,
/// as one path segment: its ID, one of its domains, or `organizations`,
/// `common` or `consumers`.
fn is_tenant(tenant: &str) -> bool {
    (1..=253).contains(&tenant.len())
        && tenant.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && !tenant.starts_with('.')
        && !tenant.contains("..")
}

/// Microsoft's endpoint `path` for `client`'s directory.
fn login(integrations: &Integrations, client: &ClientConfig, path: &str) -> String {
    let tenant = client.tenant.as_deref().unwrap_or(ANY_ORGANIZATION);
    format!("{}/{tenant}/oauth2/v2.0/{path}", integrations.microsoft_login)
}

/// The `AADSTS` code in what Microsoft said, which names its reason.
fn reason(description: &str) -> Option<&str> {
    let at = description.find("AADSTS")?;
    let code = &description[at..];
    let end = code[6..].find(|c: char| !c.is_ascii_digit()).map_or(code.len(), |n| n + 6);
    (end > 6).then(|| &code[..end])
}

const UNKNOWN_APP: &str = "Microsoft doesn't know this Application (client) ID in that directory. Check both on the app registration's Overview in Microsoft Entra.";

const NEEDS_ADMIN: &str = "Your organization lets only an administrator approve what Osom asks for. Ask one to grant admin consent to the app in Microsoft Entra (App registrations, API permissions), then sign in again.";

impl Provider for MicrosoftAccess {
    const TOOLS_COMMAND: &'static str = "microsoft-tools";
    const TOOL_KEY_ENV: &'static str = "OSOM_MICROSOFT_TOOL_KEY";
    const ROTATES: bool = true;
    const TOKEN_SCOPE: bool = true;
    const AUTHORIZE: &'static [(&'static str, &'static str)] = &[("response_mode", "query"), ("prompt", "select_account")];
    const SETUP_HELP: &'static str = "Set microsoft_client_file on the gateway to a Microsoft Entra app registration with an Osom redirect URI.";
    const CLIENT_HELP: &'static str = "Enter the app registration's Application (client) ID, a client secret's Value, and its Directory (tenant) ID or one of its domains.";
    const REDIRECT_HELP: &'static str = "The app registration does not list the redirect URI for this gateway. In Microsoft Entra, add the URI shown in Osom under Authentication, as a Web redirect URI.";

    fn flows(integrations: &Integrations) -> &Flows<Self> {
        &integrations.microsoft_flows
    }

    fn client_file(config: &ServerConfig) -> Option<&PathBuf> {
        config.microsoft_client_file.as_ref()
    }

    fn parse_client(raw: &[u8], callback: Option<&str>) -> Option<ClientConfig> {
        let entered: MicrosoftApp = serde_json::from_slice(raw).ok()?;
        let tenant = entered.tenant.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(ANY_ORGANIZATION);
        let redirect_uris = match entered.redirect_uris {
            listed if listed.is_empty() => callback.into_iter().map(str::to_owned).collect(),
            listed => listed,
        };
        is_tenant(tenant).then(|| ClientConfig {
            client_id: entered.client_id.trim().to_owned(),
            client_secret: entered.client_secret.trim().to_owned(),
            redirect_uris,
            tenant: Some(tenant.to_owned()),
        })
    }

    fn authorize_url(integrations: &Integrations, client: &ClientConfig) -> Option<Url> {
        Url::parse(&login(integrations, client, "authorize")).ok()
    }

    fn token_url(integrations: &Integrations, client: &ClientConfig) -> String {
        login(integrations, client, "token")
    }

    fn whoami(integrations: &Integrations) -> reqwest::RequestBuilder {
        integrations.http.get(format!("{}/me", integrations.graph)).query(&[("$select", "mail,userPrincipalName")])
    }

    /// Graph's `mail` for the account, else its sign-in name, which is an
    /// address for work and school accounts.
    fn address(me: &Value) -> Result<String, String> {
        [&me["mail"], &me["userPrincipalName"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find_map(email_address)
            .map(str::to_owned)
            .ok_or_else(|| "Microsoft did not give the account's email address.".into())
    }

    /// Microsoft may leave `offline_access` out of the scopes it lists: the
    /// refresh token it gave is that grant.
    fn granted(oauth: &Value) -> Vec<String> {
        let mut scopes: Vec<String> = oauth["scope"].as_str().unwrap_or("").split_whitespace().map(str::to_owned).collect();
        if oauth["refresh_token"].as_str().is_some_and(|t| !t.is_empty()) && !scopes.iter().any(|s| s.eq_ignore_ascii_case("offline_access")) {
            scopes.push("offline_access".into());
        }
        scopes
    }

    fn token_refused(error: &Value) -> Option<String> {
        let message = match reason(error["error_description"].as_str()?)? {
            "AADSTS7000215" => "Microsoft refused the client secret. Enter the secret's Value, not its Secret ID.",
            "AADSTS7000222" => "The app registration's client secret has expired. Create a new one in Microsoft Entra (Certificates & secrets), then connect again with it.",
            "AADSTS700016" => UNKNOWN_APP,
            "AADSTS50011" => Self::REDIRECT_HELP,
            "AADSTS65001" => NEEDS_ADMIN,
            _ => return None,
        };
        Some(message.into())
    }

    fn refused(error: &str, description: &str) -> String {
        match reason(description) {
            Some("AADSTS65001" | "AADSTS90094" | "AADSTS90008") => NEEDS_ADMIN.into(),
            Some("AADSTS50020" | "AADSTS50194" | "AADSTS500200") => {
                "This account isn't one the app registration takes. Sign in with an account of its organization, or check the directory entered for it in Osom.".into()
            }
            Some("AADSTS50011") => Self::REDIRECT_HELP.into(),
            Some("AADSTS700016") => UNKNOWN_APP.into(),
            _ if error == "access_denied" || error.is_empty() => "Sign-in was canceled. You can start again in Osom.".into(),
            Some(code) => format!("Microsoft refused the sign-in ({code}). Start again in Osom, or check the app registration in Microsoft Entra."),
            None => "Microsoft refused the sign-in. Start again in Osom, or check the app registration in Microsoft Entra.".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_registration_names_its_directory_and_gets_the_callback_it_lacks() {
        let callback = Some("https://home.example/_osom/microsoft/callback");
        let client = MicrosoftAccess::parse_client(br#"{"client_id":" app ","client_secret":"s3cret","tenant":"contoso.example"}"#, callback).unwrap();
        assert_eq!((client.client_id.as_str(), client.tenant.as_deref()), ("app", Some("contoso.example")));
        assert_eq!(client.redirect_uris, ["https://home.example/_osom/microsoft/callback"]);
        let any = MicrosoftAccess::parse_client(br#"{"client_id":"app","client_secret":"s","tenant":" "}"#, None).unwrap();
        assert_eq!(any.tenant.as_deref(), Some("organizations"), "work and school accounts by default");
        for tenant in ["../common", "a/b", "contoso..example", ".x", "x?y"] {
            let raw = format!(r#"{{"client_id":"app","client_secret":"s","tenant":"{tenant}"}}"#);
            assert!(MicrosoftAccess::parse_client(raw.as_bytes(), callback).is_none(), "{tenant}");
        }
    }

    #[test]
    fn what_microsoft_refused_reads_as_what_to_do() {
        assert_eq!(reason("AADSTS65001: The user or administrator has not consented. Trace ID: 1"), Some("AADSTS65001"));
        assert_eq!(reason("no code"), None);
        assert!(MicrosoftAccess::refused("consent_required", "AADSTS65001: need admin").contains("administrator"));
        assert!(MicrosoftAccess::refused("access_denied", "AADSTS90094: admin approval").contains("administrator"));
        assert!(MicrosoftAccess::refused("access_denied", "").contains("canceled"));
        assert!(MicrosoftAccess::refused("server_error", "AADSTS12345: odd").contains("AADSTS12345"));
        let secret_id = serde_json::json!({"error":"invalid_client","error_description":"AADSTS7000215: Invalid client secret provided."});
        assert!(MicrosoftAccess::token_refused(&secret_id).unwrap().contains("Value, not its Secret ID"));
        assert_eq!(MicrosoftAccess::token_refused(&serde_json::json!({"error":"invalid_grant"})), None);
    }
}
