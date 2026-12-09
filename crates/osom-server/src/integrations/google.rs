//! Signing a space in with Google: a Google Cloud Web client, Google's
//! consent screen and its userinfo.
use super::Integrations;
use super::oauth::{ClientConfig, Flows, Provider};
use crate::config::{ServerConfig, SpaceConfig};
use osom_integrations::GoogleAccess;
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

/// The JSON Google Cloud downloads for a Web client.
#[derive(Deserialize)]
struct Download {
    web: ClientConfig,
}

impl Provider for GoogleAccess {
    const TOOLS_COMMAND: &'static str = "google-tools";
    const TOOL_KEY_ENV: &'static str = "OSOM_GOOGLE_TOOL_KEY";
    const ROTATES: bool = false;
    const TOKEN_SCOPE: bool = false;
    const AUTHORIZE: &'static [(&'static str, &'static str)] = &[("access_type", "offline"), ("prompt", "consent select_account")];
    const SETUP_HELP: &'static str = "Set google_client_file on the gateway to a Google Web OAuth client with an Osom callback URL.";
    const CLIENT_HELP: &'static str = "Choose the downloaded JSON for a Google Web application with an Osom redirect URI.";
    const REDIRECT_HELP: &'static str = "The Web client does not list the redirect URI for this gateway. Add the URI shown in Osom to the client in Google Cloud, then download its JSON again.";

    fn flows(integrations: &Integrations) -> &Flows<Self> {
        &integrations.google_flows
    }

    fn client_file(config: &ServerConfig) -> Option<&PathBuf> {
        config.google_client_file.as_ref()
    }

    fn parse_client(raw: &[u8], _callback: Option<&str>) -> Option<ClientConfig> {
        serde_json::from_slice::<Download>(raw).ok().map(|d| d.web)
    }

    fn authorize_url(_: &Integrations, _: &ClientConfig) -> Option<Url> {
        Url::parse("https://accounts.google.com/o/oauth2/v2/auth").ok()
    }

    fn token_url(integrations: &Integrations, _: &ClientConfig) -> String {
        integrations.google_token.clone()
    }

    fn whoami(integrations: &Integrations) -> reqwest::RequestBuilder {
        integrations.http.get(&integrations.google_userinfo)
    }

    fn address(user: &Value) -> Result<String, String> {
        user["email"]
            .as_str()
            .filter(|s| !s.is_empty() && user["verified_email"] == true)
            .map(str::to_owned)
            .ok_or_else(|| "Google did not confirm the account email address.".into())
    }

    /// The space's choices keep it, for the new-space wizard.
    fn keep(space: &mut SpaceConfig, access: Self) {
        space.connections.google = access;
    }

    fn kept(space: &SpaceConfig) -> Self {
        space.connections.google
    }

    /// Google's from before there were others keeps its name.
    fn grant_file(id: &str) -> String {
        format!("{id}.json")
    }
}
