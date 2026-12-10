//! A stdio MCP server started by ZeroClaw for one space and one provider:
//! Google's tools (`google`) or Microsoft's (`outlook`). It reads the grant
//! again on each request, so permission changes and disconnects also apply
//! to open chats.
use super::oauth::{Grant, Provider, read_grant, renew};
use super::*;
use crate::config::{ConfigStore, ResolvedSpace, Workspaces};
use futures_util::StreamExt;
use osom_integrations::{Access, GoogleAccess, MicrosoftAccess};
use reqwest::{Client, RequestBuilder, Url};
use std::collections::BTreeMap;
use std::future::Future;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

pub(super) mod google;
mod outlook;

const MAX_RESULT: usize = 2 * 1024 * 1024;

/// One provider's tools for a space's agent.
pub(super) trait Tools: Provider {
    type Tool: Copy + Eq + 'static;
    const TOOLS: &'static [Self::Tool];
    /// The MCP server's name.
    const SERVER: &'static str;

    /// The access the tool needs: any one of these services at this level.
    fn needs(tool: Self::Tool) -> &'static [(Self::Service, Access)];

    /// Its name, what it does, and its required and optional arguments.
    fn spec(tool: Self::Tool) -> (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);

    /// The JSON schema of the argument `key`; a string unless it says.
    fn argument(_key: &str) -> Option<Value> {
        None
    }

    /// Why the provider refused a request, from its status and answer.
    fn describe(status: StatusCode, _body: &[u8]) -> String {
        format!("{} returned HTTP {}.", Self::NAME, status.as_u16())
    }

    fn call(
        api: &Api<'_>,
        tool: Self::Tool,
        args: &Value,
        access: Self,
        space: ResolvedSpace,
    ) -> impl Future<Output = Result<Value, CallError>>;
}

fn allowed<P: Tools>(tool: P::Tool, access: P) -> bool {
    P::needs(tool).iter().any(|(service, level)| access.level(*service) >= *level)
}

fn schema<P: Tools>(tool: P::Tool) -> Value {
    let (name, description, required, optional) = P::spec(tool);
    let mut props = serde_json::Map::new();
    for &key in required.iter().chain(optional.iter()) {
        props.insert(key.into(), P::argument(key).unwrap_or_else(|| json!({"type":"string"})));
    }
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}})
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("Missing {key}."))
}

/// The event the agent gave, as an object with at least one field.
fn event_object(args: &Value) -> Result<&serde_json::Map<String, Value>, String> {
    args["event"].as_object().filter(|fields| !fields.is_empty()).ok_or_else(|| "Missing event object.".into())
}

/// `s`, something the agent named (`what`), as one segment of an API URL.
fn segment<'a>(s: &'a str, what: &str) -> Result<&'a str, String> {
    if s.is_empty() || s.len() > 1024 || matches!(s, "." | "..") || s.chars().any(char::is_control) {
        return Err(format!("Invalid {what}."));
    }
    Ok(s)
}

/// The API at `base` with `segments` after it, each one segment however it
/// is spelled.
fn endpoint(base: &str, segments: &[&str]) -> Result<Url, String> {
    let mut url = Url::parse(base).map_err(|_| "Invalid API endpoint.")?;
    url.path_segments_mut().map_err(|_| "Invalid API endpoint.")?.extend(segments);
    Ok(url)
}

/// Why a tool call failed.
pub(super) enum CallError {
    /// The provider refused the access token.
    Unauthorized,
    Message(String),
}

impl From<String> for CallError {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl From<&str> for CallError {
    fn from(message: &str) -> Self {
        Self::Message(message.to_string())
    }
}

/// A provider's API, as the agent's access token reaches it.
pub(super) struct Api<'a> {
    pub http: &'a Client,
    pub bearer: &'a str,
    pub integrations: &'a Integrations,
    name: &'static str,
    describe: fn(StatusCode, &[u8]) -> String,
}

impl Api<'_> {
    pub async fn bytes(&self, req: RequestBuilder) -> Result<Vec<u8>, CallError> {
        let unavailable = || format!("{} is unavailable.", self.name);
        let response = req.bearer_auth(self.bearer).send().await.map_err(|_| unavailable())?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(CallError::Unauthorized);
        }
        let (body, whole) = read(response).await.map_err(|()| format!("The {} response was interrupted.", self.name))?;
        if !status.is_success() {
            return Err(CallError::Message((self.describe)(status, &body)));
        }
        if !whole {
            return Err("Result exceeds 2 MiB. Request a smaller range or file.".into());
        }
        Ok(body)
    }

    pub async fn json(&self, req: RequestBuilder) -> Result<Value, CallError> {
        let body = self.bytes(req).await?;
        // A deletion is answered with no body.
        if body.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&body).map_err(|_| format!("Invalid response from {}.", self.name).into())
    }
}

/// Up to [`MAX_RESULT`] bytes of the response's body, and whether that is
/// all of it.
async fn read(response: reqwest::Response) -> Result<(Vec<u8>, bool), ()> {
    let mut data = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ())?;
        if chunk.len() > MAX_RESULT - data.len() {
            return Ok((data, false));
        }
        data.extend_from_slice(&chunk);
    }
    Ok((data, true))
}

/// The access token one tools process keeps between requests.
pub(super) struct CachedToken {
    /// The refresh token of the sign-in it was renewed for.
    refresh: String,
    token: String,
    expires: Instant,
}

async fn bearer<P: Provider>(
    service: &Integrations,
    store: &ConfigStore,
    space: &str,
    grant: &Grant<P>,
    cache: &mut Option<CachedToken>,
) -> Result<String, String> {
    let name = P::NAME;
    let client = grant.client(store).map_err(|_| format!("The gateway needs its {name} OAuth client."))?;
    if grant.client_id != client.client_id {
        return Err(format!("The {name} client changed. Reconnect this space."));
    }
    if let Some(c) = cache
        && c.expires > Instant::now()
        && c.refresh == grant.refresh_token
    {
        return Ok(c.token.clone());
    }
    let (status, data) = renew(service, store, space, grant, &client).await.map_err(|()| format!("{name} is unavailable."))?;
    if data["error"] == "invalid_grant" {
        return Err(format!("{name} access expired. Reconnect the account in the space settings."));
    }
    if !status.is_success() {
        return Err(P::token_refused(&data)
            .unwrap_or_else(|| format!("{name} could not renew access (HTTP {}). Try again.", status.as_u16())));
    }
    let token = text(&data, "access_token")?.to_owned();
    let lifetime = data["expires_in"].as_u64().unwrap_or(0).min(3600).saturating_sub(60);
    *cache = Some(CachedToken {
        refresh: grant.refresh_token.clone(),
        token: token.clone(),
        expires: Instant::now() + Duration::from_secs(lifetime),
    });
    Ok(token)
}

/// Whether `grant` gives `agent` the tools of `space` now: the space is
/// open and the agent's alone, and ZeroClaw gives the agent its server.
fn gives<P: Provider>(config: &ServerConfig, ws: &Workspaces, space: &str, agent: &str, grant: &Grant<P>) -> bool {
    grant.agent == agent && ws.has_mcp_bundle(agent, &grant.binding) && owner(config, space).is_ok_and(|s| s.agent == agent)
}

/// The tools each agent's Google and Microsoft servers list, by agent:
/// what `tools/list` answers it ([`dispatch`]). An agent without any is
/// left out.
#[derive(PartialEq)]
pub(super) struct Listing(BTreeMap<String, Vec<&'static str>>);

impl Listing {
    pub(super) fn now(store: &ConfigStore) -> Self {
        let mut listing = Self(BTreeMap::new());
        listing.add::<GoogleAccess>(store);
        listing.add::<MicrosoftAccess>(store);
        listing
    }

    /// The tools `P`'s grants give each agent.
    fn add<P: Tools>(&mut self, store: &ConfigStore) {
        let config = store.get();
        let ws = Workspaces::new(config.zeroclaw.dir());
        for (space, s) in &config.spaces {
            let Some(grant) = read_grant::<P>(store, space).ok().flatten() else { continue };
            if gives(&config, &ws, space, &s.agent, &grant) {
                let tools = P::TOOLS.iter().filter(|t| allowed(**t, grant.account.access)).map(|t| P::spec(*t).0);
                self.0.entry(s.agent.clone()).or_default().extend(tools);
            }
        }
    }

    /// The agents whose tools differ in `other`.
    pub(super) fn changed<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a str> {
        let differ = self.0.iter().filter(|(agent, tools)| other.0.get(*agent) != Some(tools));
        let added = other.0.iter().filter(|(agent, _)| !self.0.contains_key(*agent));
        differ.chain(added).map(|(agent, _)| agent.as_str())
    }
}

pub(super) async fn dispatch<P: Tools>(
    request: &Value,
    store: &ConfigStore,
    space: &str,
    agent: &str,
    service: &Integrations,
    tool_key: &str,
    cache: &mut Option<CachedToken>,
) -> Result<Value, (i32, String)> {
    let method = request["method"].as_str().unwrap_or("");
    if method == "initialize" {
        return Ok(
            json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":P::SERVER,"version":env!("CARGO_PKG_VERSION")}}),
        );
    }
    if method == "ping" {
        return Ok(json!({}));
    }
    if !matches!(method, "tools/list" | "tools/call") {
        return Err((-32601, "Unknown MCP method.".into()));
    }
    let config = store.get();
    let ws = Workspaces::new(config.zeroclaw.dir());
    let grant = read_grant::<P>(store, space)
        .map_err(|_| (-32603, "Could not read the connection.".into()))?
        .filter(|g| !tool_key.is_empty() && g.tool_key == tool_key && gives(&config, &ws, space, agent, g));
    let tools = P::TOOLS.iter().copied().filter(|t| grant.as_ref().is_some_and(|g| allowed(*t, g.account.access)));
    if method == "tools/list" {
        return Ok(json!({"tools":tools.map(schema::<P>).collect::<Vec<_>>()}));
    }
    let params = &request["params"];
    let tool = tools
        .into_iter()
        .find(|t| params["name"] == P::spec(*t).0)
        .ok_or((-32602, "This tool is not enabled for this space.".into()))?;
    let grant = grant.expect("allowed tool has a grant");
    let result: Result<Value, String> = async {
        let resolved = ResolvedSpace::resolve(&config, &ws, space).ok_or("This space is unavailable.")?;
        // Only a tool that reads may be sent twice.
        let can_retry = P::needs(tool).iter().all(|(_, level)| *level == Access::Read);
        for attempt in 0..2 {
            let access = bearer(service, store, space, &grant, cache).await?;
            let api = Api { http: &service.http, bearer: &access, integrations: service, name: P::NAME, describe: P::describe };
            match P::call(&api, tool, &params["arguments"], grant.account.access, resolved.clone()).await {
                Ok(result) => return Ok(result),
                Err(CallError::Message(message)) => return Err(message),
                Err(CallError::Unauthorized) => {
                    *cache = None;
                    if !can_retry || attempt == 1 {
                        break;
                    }
                }
            }
        }
        Err(format!("{} rejected the access token. Retry, or reconnect the account in space settings.", P::NAME))
    }
    .await;
    let (is_error, message) = match result {
        Ok(v) => (false, v.to_string()),
        Err(e) => (true, e),
    };
    Ok(json!({"isError":is_error,"content":[{"type":"text","text":message}]}))
}

/// Google's tools for `space`'s `agent`, on stdio.
pub async fn serve_google_tools(store: ConfigStore, space: &str, agent: &str) -> Result<(), String> {
    serve::<GoogleAccess>(store, space, agent).await
}

/// Microsoft's tools for `space`'s `agent`, on stdio.
pub async fn serve_microsoft_tools(store: ConfigStore, space: &str, agent: &str) -> Result<(), String> {
    serve::<MicrosoftAccess>(store, space, agent).await
}

async fn serve<P: Tools>(store: ConfigStore, space: &str, agent: &str) -> Result<(), String> {
    let service = Integrations::default();
    let tool_key = std::env::var(P::TOOL_KEY_ENV).unwrap_or_default();
    let mut cache = None;
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    loop {
        let mut line = String::new();
        if (&mut reader).take(2_097_153).read_line(&mut line).await.map_err(|e| e.to_string())? == 0 {
            break;
        }
        if line.len() > 2_097_152 {
            return Err("MCP request exceeds 2 MiB.".into());
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = req.get("id") else { continue };
        let reply = match dispatch::<P>(&req, &store, space, agent, &service, &tool_key, &mut cache).await {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err((code, message)) => json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}),
        };
        stdout.write_all(format!("{reply}\n").as_bytes()).await.map_err(|e| e.to_string())?;
        stdout.flush().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}
