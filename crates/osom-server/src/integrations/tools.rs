//! A stdio MCP server started by ZeroClaw for one space. Read the grant again on
//! each request so permission changes and disconnects also apply to open chats.
use super::google::{Grant, read_grant};
use super::*;
use crate::config::{ConfigStore, ResolvedSpace, Workspaces};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use osom_integrations::{Access, GoogleAccess, GoogleService};
use reqwest::{Client, RequestBuilder, Url};
use std::collections::BTreeMap;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

mod calendar;

#[derive(Clone)]
pub(super) struct Endpoints {
    pub drive: String,
    pub upload: String,
    pub docs: String,
    pub sheets: String,
    pub gmail: String,
    pub calendar: String,
}
impl Default for Endpoints {
    fn default() -> Self {
        Self {
            drive: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3/files".into(),
            gmail: "https://gmail.googleapis.com/gmail/v1/users/me/messages".into(),
            docs: "https://docs.googleapis.com/v1/documents".into(),
            sheets: "https://sheets.googleapis.com/v4/spreadsheets".into(),
            calendar: "https://www.googleapis.com/calendar/v3".into(),
        }
    }
}
const MAX_RESULT: usize = 2 * 1024 * 1024;
const MAX_UPLOAD: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Search,
    File,
    Upload,
    Messages,
    Message,
    Doc,
    CreateDoc,
    EditDoc,
    Sheet,
    CreateSheet,
    WriteCells,
    Calendars,
    Events,
    Event,
    CreateEvent,
    UpdateEvent,
    DeleteEvent,
}
use Tool::*;
const TOOLS: &[Tool] = &[
    Search,
    File,
    Upload,
    Messages,
    Message,
    Doc,
    CreateDoc,
    EditDoc,
    Sheet,
    CreateSheet,
    WriteCells,
    Calendars,
    Events,
    Event,
    CreateEvent,
    UpdateEvent,
    DeleteEvent,
];

impl Tool {
    /// The access the tool needs: any one of these services at this level.
    fn needs(self) -> &'static [(GoogleService, Access)] {
        use Access::{Read, Write};
        use GoogleService::{Calendar, Docs, Drive, Gmail, Sheets};
        match self {
            Search => &[(Drive, Read), (Docs, Read), (Sheets, Read)],
            File => &[(Drive, Read)],
            Upload => &[(Drive, Write)],
            Messages | Message => &[(Gmail, Read)],
            Doc => &[(Docs, Read)],
            CreateDoc | EditDoc => &[(Docs, Write)],
            Sheet => &[(Sheets, Read)],
            CreateSheet | WriteCells => &[(Sheets, Write)],
            Calendars | Events | Event => &[(Calendar, Read)],
            CreateEvent | UpdateEvent | DeleteEvent => &[(Calendar, Write)],
        }
    }
    fn allowed(self, a: GoogleAccess) -> bool {
        self.needs().iter().any(|(service, level)| service.level(a) >= *level)
    }
    fn spec(
        self,
    ) -> (
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
    ) {
        match self {
            Search => (
                "search_files",
                "Search Drive file contents and names, or document and spreadsheet titles when Drive access is off. Omit query to list recent files.",
                &[],
                &["query", "page_token"],
            ),
            File => (
                "read_file",
                "Read a Drive file by ID. Workspace documents are exported as text and spreadsheets as CSV.",
                &["id"],
                &[],
            ),
            Upload => (
                "upload_file",
                "Upload a committed file from this Osom space to Drive (up to 5 MiB). Supply its relative path and optionally a destination folder ID and MIME type.",
                &["path"],
                &["folder_id", "mime_type"],
            ),
            Messages => (
                "search_gmail",
                "Search Gmail with Gmail search syntax. Returns message IDs.",
                &[],
                &["query", "page_token"],
            ),
            Message => (
                "read_gmail",
                "Read the headers and message text of a Gmail message by ID.",
                &["id"],
                &[],
            ),
            Doc => (
                "read_document",
                "Read a Google Doc by document ID.",
                &["id"],
                &[],
            ),
            CreateDoc => (
                "create_document",
                "Create a blank Google Doc with a title.",
                &["title"],
                &[],
            ),
            EditDoc => (
                "edit_document",
                "Apply an array of Google Docs batchUpdate requests to a document.",
                &["id", "requests"],
                &[],
            ),
            Sheet => (
                "read_spreadsheet",
                "Read spreadsheet metadata, or values in an A1 range.",
                &["id"],
                &["range"],
            ),
            CreateSheet => (
                "create_spreadsheet",
                "Create a blank Google spreadsheet with a title.",
                &["title"],
                &[],
            ),
            WriteCells => (
                "write_cells",
                "Write rows of literal values to an A1 range in a Google spreadsheet.",
                &["id", "range", "values"],
                &[],
            ),
            Calendars => (
                "list_calendars",
                "List the Google calendars this account sees, with their IDs, time zones and whether it can edit them.",
                &[],
                &["page_token"],
            ),
            Events => (
                "search_events",
                "List the events of a Google calendar from time_min, soonest first, recurring ones as each occurrence. Times are RFC 3339, such as 2026-12-02T00:00:00+01:00. Optionally stop at time_max or match text in query. read_event gives an event's description and guests.",
                &["time_min"],
                &["time_max", "query", "calendar_id", "page_token"],
            ),
            Event => (
                "read_event",
                "Read a Google Calendar event by ID.",
                &["id"],
                &["calendar_id"],
            ),
            CreateEvent => (
                "create_event",
                "Create an event from a Google Calendar event object: summary, start and end (dateTime with an offset, or date for all day), and optionally description, location, attendees and recurrence. Guests are not emailed.",
                &["event"],
                &["calendar_id"],
            ),
            UpdateEvent => (
                "update_event",
                "Change an event: only the fields in the Google Calendar event object given. Guests are not emailed.",
                &["id", "event"],
                &["calendar_id"],
            ),
            DeleteEvent => (
                "delete_event",
                "Delete an event by ID. Guests are not emailed.",
                &["id"],
                &["calendar_id"],
            ),
        }
    }
    fn schema(self) -> Value {
        let (name, description, required, optional) = self.spec();
        let mut props = serde_json::Map::new();
        for &key in required.iter().chain(optional.iter()) {
            let schema = match key {
                "requests" => json!({"type":"array","items":{"type":"object"}}),
                "event" => json!({"type":"object"}),
                "calendar_id" => json!({"type":"string","description":"Defaults to the account's own calendar."}),
                "values" => {
                    json!({"type":"array","items":{"type":"array","items":{"type":["string","number","boolean"]}}})
                }
                _ => json!({"type":"string"}),
            };
            props.insert(key.into(), schema);
        }
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}})
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("Missing {key}."))
}
/// `req` continuing from the `page_token` a previous page gave.
fn paged(req: RequestBuilder, args: &Value) -> RequestBuilder {
    match args["page_token"].as_str().filter(|p| !p.is_empty()) {
        Some(token) => req.query(&[("pageToken", token)]),
        None => req,
    }
}

/// `s`, something the agent named (`what`), as one segment of a Google URL.
fn segment<'a>(s: &'a str, what: &str) -> Result<&'a str, String> {
    if s.is_empty() || s.len() > 1024 || matches!(s, "." | "..") || s.chars().any(char::is_control) {
        return Err(format!("Invalid {what}."));
    }
    Ok(s)
}

/// The Google API at `base` with `segments` after it, each one segment
/// however it is spelled.
fn endpoint(base: &str, segments: &[&str]) -> Result<Url, String> {
    let mut url = Url::parse(base).map_err(|_| "Invalid Google endpoint.")?;
    url.path_segments_mut().map_err(|_| "Invalid Google endpoint.")?.extend(segments);
    Ok(url)
}

fn file_id(s: &str) -> Result<&str, String> {
    if s.is_empty()
        || s.len() > 256
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Invalid Google file or message ID.".into());
    }
    Ok(s)
}

async fn read_body(response: reqwest::Response) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!(
            "Google returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    let mut data = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| "The Google response was interrupted.")?;
        if chunk.len() > MAX_RESULT - data.len() {
            return Err("Result exceeds 2 MiB. Request a smaller range or file.".into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

/// Gmail's full message is a tree of MIME parts with base64url-encoded bodies.
fn read_message(message: &Value) -> Value {
    use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
    let payload = &message["payload"];
    let mut plain = Vec::new();
    let mut html = Vec::new();
    let mut parts = vec![payload];
    while let Some(part) = parts.pop() {
        if part["filename"]
            .as_str()
            .is_some_and(|name| !name.is_empty())
        {
            continue;
        }
        if let Some(nested) = part["parts"].as_array() {
            parts.extend(nested.iter().rev());
        }
        let target = match part["mimeType"].as_str() {
            Some("text/plain") => &mut plain,
            Some("text/html") => &mut html,
            _ => continue,
        };
        if let Some(data) = part["body"]["data"].as_str()
            && let Ok(bytes) = URL_SAFE_NO_PAD
                .decode(data)
                .or_else(|_| URL_SAFE.decode(data))
        {
            target.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    let headers: Vec<_> = payload["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| {
            h["name"].as_str().is_some_and(|n| {
                ["From", "To", "Cc", "Date", "Subject"]
                    .iter()
                    .any(|f| n.eq_ignore_ascii_case(f))
            })
        })
        .collect();
    let text = if plain.is_empty() {
        html.join("\n")
    } else {
        plain.join("\n")
    };
    json!({"id":message["id"],"threadId":message["threadId"],"headers":headers,"snippet":message["snippet"],"text":text})
}

enum GoogleError {
    Unauthorized,
    Message(String),
}

impl From<String> for GoogleError {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl From<&str> for GoogleError {
    fn from(message: &str) -> Self {
        Self::Message(message.to_string())
    }
}

struct GoogleApi<'a> {
    http: &'a Client,
    bearer: &'a str,
    endpoints: &'a Endpoints,
}

impl GoogleApi<'_> {
    async fn bytes(&self, req: RequestBuilder) -> Result<Vec<u8>, GoogleError> {
        let response = req
            .bearer_auth(self.bearer)
            .send()
            .await
            .map_err(|_| "Google is unavailable.")?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(GoogleError::Unauthorized);
        }
        Ok(read_body(response).await?)
    }
    async fn json(&self, req: RequestBuilder) -> Result<Value, GoogleError> {
        let body = self.bytes(req).await?;
        // Google answers a deletion with no body.
        if body.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&body).map_err(|_| "Invalid response from Google.".into())
    }
    fn search_files(&self, args: &Value, access: GoogleAccess) -> RequestBuilder {
        let drive = &self.endpoints.drive;
        let mut filters = vec!["trashed = false".to_string()];
        let drive_on = GoogleService::Drive.level(access) != Access::Off;
        if let Some(q) = args["query"].as_str().filter(|s| !s.is_empty()) {
            let literal = q.replace('\\', "\\\\").replace('\'', "\\'");
            let field = if drive_on { "fullText" } else { "name" };
            filters.push(format!("{field} contains '{literal}'"));
        }
        // With Drive, every file but the types switched off; without it,
        // only the types switched on.
        let typed = GoogleService::ALL.into_iter().filter_map(|s| Some((s.drive_mime()?, s.level(access) != Access::Off)));
        if drive_on {
            filters.extend(typed.filter(|(_, on)| !on).map(|(mime, _)| format!("mimeType != '{mime}'")));
        } else {
            let formats: Vec<_> = typed.filter(|(_, on)| *on).map(|(mime, _)| format!("mimeType = '{mime}'")).collect();
            filters.push(format!("({})", formats.join(" or ")));
        }
        let req = self.http.get(format!("{drive}/files")).query(&[
            ("q", filters.join(" and ")),
            ("orderBy", "modifiedTime desc".into()),
            (
                "fields",
                "nextPageToken,files(id,name,mimeType,webViewLink,modifiedTime)".into(),
            ),
            ("pageSize", "50".into()),
            ("supportsAllDrives", "true".into()),
            ("includeItemsFromAllDrives", "true".into()),
        ]);
        paged(req, args)
    }

    async fn read_file(&self, id: &str, access: GoogleAccess) -> Result<Value, GoogleError> {
        let base = format!("{}/files/{}", self.endpoints.drive, id);
        let meta = self
            .json(
                self.http
                    .get(&base)
                    .query(&[("fields", "name,mimeType"), ("supportsAllDrives", "true")]),
            )
            .await?;
        let mime = meta["mimeType"].as_str().unwrap_or("");
        let service = GoogleService::of_drive_mime(mime);
        if service.is_some_and(|s| s.level(access) == Access::Off) {
            return Err("Reading this Google file type is off for this space.".into());
        }
        // Google's own documents are exported as text; other files are read as they are.
        let req = match service {
            Some(GoogleService::Docs) => self.http.get(format!("{base}/export")).query(&[("mimeType", "text/plain")]),
            Some(GoogleService::Sheets) => self.http.get(format!("{base}/export")).query(&[("mimeType", "text/csv")]),
            _ => self.http.get(base).query(&[("alt", "media"), ("supportsAllDrives", "true")]),
        };
        let data = self.bytes(req).await?;
        Ok(match String::from_utf8(data) {
            Ok(content) => json!({"name":meta["name"],"text":content}),
            Err(e) => json!({"name":meta["name"],"base64":STANDARD.encode(e.as_bytes())}),
        })
    }

    async fn upload_file(
        &self,
        args: &Value,
        space: ResolvedSpace,
    ) -> Result<RequestBuilder, String> {
        let path = text(args, "path")?.to_owned();
        let (filename, bytes) = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let repo = osom_spaces::Space::open(&space.dir).map_err(|e| e.to_string())?;
            let file = repo
                .read_committed(&path, MAX_UPLOAD)
                .map_err(|e| e.to_string())?;
            Ok((
                path.rsplit('/').next().unwrap_or(&path).to_owned(),
                file.bytes,
            ))
        })
        .await
        .map_err(|_| "Could not read the space file.")??;
        let mime = args["mime_type"]
            .as_str()
            .unwrap_or("application/octet-stream");
        if mime.is_empty()
            || !mime
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/.+-_".contains(&b))
        {
            return Err("Invalid MIME type.".into());
        }
        let mut metadata = json!({"name":filename,"mimeType":mime});
        if let Some(folder) = args["folder_id"].as_str() {
            metadata["parents"] = json!([file_id(folder)?]);
        }
        let boundary = format!("osom_{:032x}", rand::random::<u128>());
        let mut body=format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: {mime}\r\n\r\n").into_bytes();
        body.extend(bytes);
        body.extend(format!("\r\n--{boundary}--\r\n").bytes());
        Ok(self
            .http
            .post(&self.endpoints.upload)
            .query(&[
                ("uploadType", "multipart"),
                ("supportsAllDrives", "true"),
                ("fields", "id,name,webViewLink"),
            ])
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body))
    }

    async fn call(
        &self,
        tool: Tool,
        args: &Value,
        a: GoogleAccess,
        space: ResolvedSpace,
    ) -> Result<Value, GoogleError> {
        let Endpoints {
            gmail,
            docs,
            sheets,
            ..
        } = self.endpoints;
        let id = || file_id(text(args, "id")?);
        let title = || text(args, "title");
        let cal = calendar::Calendar { http: self.http, base: &self.endpoints.calendar, args };
        let req = match tool {
            Calendars => cal.list()?,
            Events => cal.search()?,
            Event => cal.read()?,
            CreateEvent => cal.create()?,
            UpdateEvent => cal.update()?,
            DeleteEvent => cal.delete()?,
            Search => self.search_files(args, a),
            File => return self.read_file(id()?, a).await,
            Upload => self.upload_file(args, space).await?,
            Messages => {
                let query = args["query"].as_str().unwrap_or("");
                paged(self.http.get(gmail).query(&[("q", query), ("maxResults", "40")]), args)
            }
            Message => {
                let request = self
                    .http
                    .get(format!("{gmail}/{}", id()?))
                    .query(&[("format", "full")]);
                return Ok(read_message(&self.json(request).await?));
            }
            Doc => self.http.get(format!("{docs}/{}", id()?)),
            CreateDoc => self.http.post(docs).json(&json!({"title": title()?})),
            EditDoc => {
                let edits = args["requests"]
                    .as_array()
                    .ok_or("Missing requests array.")?;
                self.http
                    .post(format!("{docs}/{}:batchUpdate", id()?))
                    .json(&json!({"requests": edits}))
            }
            CreateSheet => self
                .http
                .post(sheets)
                .json(&json!({"properties": {"title": title()?}})),
            Sheet | WriteCells => {
                let id = id()?;
                if tool == Sheet && args["range"].is_null() {
                    self.http.get(endpoint(sheets, &[id])?)
                } else {
                    let range = segment(text(args, "range")?, "A1 range")?;
                    let url = endpoint(sheets, &[id, "values", range])?;
                    if tool == Sheet {
                        self.http.get(url)
                    } else {
                        let rows = args["values"].as_array().ok_or("Missing rows of values.")?;
                        self.http
                            .put(url)
                            .query(&[("valueInputOption", "RAW")])
                            .json(&json!({"values": rows}))
                    }
                }
            }
        };
        self.json(req).await
    }
}

pub(super) struct CachedToken {
    refresh: String,
    token: String,
    expires: Instant,
}

async fn bearer(
    service: &Integrations,
    store: &ConfigStore,
    grant: &Grant,
    cache: &mut Option<CachedToken>,
) -> Result<String, String> {
    let client = grant
        .client(store)
        .map_err(|_| "The gateway needs its Google OAuth client.")?;
    if grant.client_id != client.client_id {
        return Err("The Google client changed. Reconnect this space.".into());
    }
    if let Some(c) = cache
        && c.expires > Instant::now()
        && c.refresh == grant.refresh_token
    {
        return Ok(c.token.clone());
    }
    let (status, data) = super::google::renew(service, grant, &client)
        .await
        .map_err(|()| "Google is unavailable.")?;
    if data["error"] == "invalid_grant" {
        return Err("Google access expired. Reconnect the account in the space settings.".into());
    }
    if !status.is_success() {
        return Err(format!(
            "Google could not renew access (HTTP {}). Try again.",
            status.as_u16()
        ));
    }
    let token = text(&data, "access_token")?.to_owned();
    *cache = Some(CachedToken {
        refresh: grant.refresh_token.clone(),
        token: token.clone(),
        expires: Instant::now()
            + Duration::from_secs(
                data["expires_in"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(3600)
                    .saturating_sub(60),
            ),
    });
    Ok(token)
}

/// Whether `grant` gives `agent` the Google tools of `space` now: the space
/// is open and the agent's alone, and ZeroClaw gives the agent its server.
fn gives(config: &ServerConfig, ws: &Workspaces, space: &str, agent: &str, grant: &Grant) -> bool {
    grant.agent == agent
        && ws.has_mcp_bundle(agent, &grant.binding)
        && owner(config, space).is_ok_and(|s| s.agent == agent)
}

/// The tools each agent's Google server lists, by agent: what `tools/list`
/// answers it ([`dispatch`]). An agent without any is left out.
#[derive(PartialEq)]
pub(super) struct Listing(BTreeMap<String, Vec<Tool>>);

impl Listing {
    pub(super) fn now(store: &ConfigStore) -> Self {
        let config = store.get();
        let ws = Workspaces::new(config.zeroclaw.dir());
        let listed = config.spaces.iter().filter_map(|(space, s)| {
            let grant = read_grant(store, space).ok()??;
            let tools = TOOLS.iter().copied().filter(|t| t.allowed(grant.account.access));
            gives(&config, &ws, space, &s.agent, &grant).then(|| (s.agent.clone(), tools.collect()))
        });
        Self(listed.collect())
    }

    /// The agents whose tools differ in `other`.
    pub(super) fn changed<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a str> {
        let differ = self.0.iter().filter(|(agent, tools)| other.0.get(*agent) != Some(tools));
        let added = other.0.iter().filter(|(agent, _)| !self.0.contains_key(*agent));
        differ.chain(added).map(|(agent, _)| agent.as_str())
    }
}

pub(super) async fn dispatch(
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
            json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"osom-google","version":env!("CARGO_PKG_VERSION")}}),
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
    let grant = read_grant(store, space)
        .map_err(|_| (-32603, "Could not read the connection.".into()))?
        .filter(|g| {
            !tool_key.is_empty() && g.tool_key == tool_key && gives(&config, &ws, space, agent, g)
        });
    let tools = TOOLS
        .iter()
        .copied()
        .filter(|t| grant.as_ref().is_some_and(|g| t.allowed(g.account.access)));
    if method == "tools/list" {
        return Ok(json!({"tools":tools.map(Tool::schema).collect::<Vec<_>>()}));
    }
    let params = &request["params"];
    let tool = tools
        .into_iter()
        .find(|t| params["name"] == t.spec().0)
        .ok_or((-32602, "This tool is not enabled for this space.".into()))?;
    let grant = grant.expect("allowed tool has a grant");
    let result: Result<Value, String> = async {
        let resolved =
            ResolvedSpace::resolve(&config, &ws, space).ok_or("This space is unavailable.")?;
        // Only a tool that reads may be sent twice.
        let can_retry = tool.needs().iter().all(|(_, level)| *level == Access::Read);
        for attempt in 0..2 {
            let access = bearer(service, store, &grant, cache).await?;
            let api = GoogleApi {
                http: &service.http,
                bearer: &access,
                endpoints: &service.google_apis,
            };
            match api
                .call(
                    tool,
                    &params["arguments"],
                    grant.account.access,
                    resolved.clone(),
                )
                .await
            {
                Ok(result) => return Ok(result),
                Err(GoogleError::Message(message)) => return Err(message),
                Err(GoogleError::Unauthorized) => {
                    *cache = None;
                    if !can_retry || attempt == 1 {
                        break;
                    }
                }
            }
        }
        Err(
            "Google rejected the access token. Retry, or reconnect the account in space settings."
                .into(),
        )
    }
    .await;
    let (is_error, message) = match result {
        Ok(v) => (false, v.to_string()),
        Err(e) => (true, e),
    };
    Ok(json!({"isError":is_error,"content":[{"type":"text","text":message}]}))
}

pub async fn serve_tools(store: ConfigStore, space: &str, agent: &str) -> Result<(), String> {
    let service = Integrations::default();
    let tool_key = std::env::var("OSOM_GOOGLE_TOOL_KEY").unwrap_or_default();
    let mut cache = None;
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    loop {
        let mut line = String::new();
        if (&mut reader)
            .take(2_097_153)
            .read_line(&mut line)
            .await
            .map_err(|e| e.to_string())?
            == 0
        {
            break;
        }
        if line.len() > 2_097_152 {
            return Err("MCP request exceeds 2 MiB.".into());
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = req.get("id") else { continue };
        let reply =
            match dispatch(&req, &store, space, agent, &service, &tool_key, &mut cache).await {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err((code, message)) => {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
                }
            };
        stdout
            .write_all(format!("{reply}\n").as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdout.flush().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}
