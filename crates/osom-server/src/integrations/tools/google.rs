//! Google's tools: Drive, Gmail, Docs, Sheets, and Calendar (`calendar`).
use super::{Api, CallError, Tools, endpoint, segment, text};
use crate::config::ResolvedSpace;
use base64::{Engine, engine::general_purpose::STANDARD};
use osom_integrations::{Access, GoogleAccess, GoogleService, ProviderAccess};
use reqwest::RequestBuilder;
use serde_json::{Value, json};

mod calendar;

#[derive(Clone)]
pub(in crate::integrations) struct Endpoints {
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
const MAX_UPLOAD: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::integrations) enum Tool {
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

impl Tools for GoogleAccess {
    type Tool = Tool;
    const TOOLS: &'static [Tool] = &[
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
    const SERVER: &'static str = "osom-google";

    fn needs(tool: Tool) -> &'static [(GoogleService, Access)] {
        use Access::{Read, Write};
        use GoogleService::{Calendar, Docs, Drive, Gmail, Sheets};
        match tool {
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

    fn spec(tool: Tool) -> (&'static str, &'static str, &'static [&'static str], &'static [&'static str]) {
        match tool {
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
            Messages => ("search_gmail", "Search Gmail with Gmail search syntax. Returns message IDs.", &[], &["query", "page_token"]),
            Message => ("read_gmail", "Read the headers and message text of a Gmail message by ID.", &["id"], &[]),
            Doc => ("read_document", "Read a Google Doc by document ID.", &["id"], &[]),
            CreateDoc => ("create_document", "Create a blank Google Doc with a title.", &["title"], &[]),
            EditDoc => ("edit_document", "Apply an array of Google Docs batchUpdate requests to a document.", &["id", "requests"], &[]),
            Sheet => ("read_spreadsheet", "Read spreadsheet metadata, or values in an A1 range.", &["id"], &["range"]),
            CreateSheet => ("create_spreadsheet", "Create a blank Google spreadsheet with a title.", &["title"], &[]),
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
            Event => ("read_event", "Read a Google Calendar event by ID.", &["id"], &["calendar_id"]),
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
            DeleteEvent => ("delete_event", "Delete an event by ID. Guests are not emailed.", &["id"], &["calendar_id"]),
        }
    }

    fn argument(key: &str) -> Option<Value> {
        Some(match key {
            "requests" => json!({"type":"array","items":{"type":"object"}}),
            "event" => json!({"type":"object"}),
            "calendar_id" => json!({"type":"string","description":"Defaults to the account's own calendar."}),
            "values" => json!({"type":"array","items":{"type":"array","items":{"type":["string","number","boolean"]}}}),
            _ => return None,
        })
    }

    async fn call(api: &Api<'_>, tool: Tool, args: &Value, a: GoogleAccess, space: ResolvedSpace) -> Result<Value, CallError> {
        let http = api.http;
        let Endpoints { gmail, docs, sheets, .. } = &api.integrations.google_apis;
        let id = || file_id(text(args, "id")?);
        let title = || text(args, "title");
        let cal = calendar::Calendar { http, base: &api.integrations.google_apis.calendar, args };
        let req = match tool {
            Calendars => cal.list()?,
            Events => cal.search()?,
            Event => cal.read()?,
            CreateEvent => cal.create()?,
            UpdateEvent => cal.update()?,
            DeleteEvent => cal.delete()?,
            Search => search_files(api, args, a),
            File => return read_file(api, id()?, a).await,
            Upload => upload_file(api, args, space).await?,
            Messages => {
                let query = args["query"].as_str().unwrap_or("");
                paged(http.get(gmail).query(&[("q", query), ("maxResults", "40")]), args)
            }
            Message => {
                let request = http.get(format!("{gmail}/{}", id()?)).query(&[("format", "full")]);
                return Ok(read_message(&api.json(request).await?));
            }
            Doc => http.get(format!("{docs}/{}", id()?)),
            CreateDoc => http.post(docs).json(&json!({"title": title()?})),
            EditDoc => {
                let edits = args["requests"].as_array().ok_or("Missing requests array.")?;
                http.post(format!("{docs}/{}:batchUpdate", id()?)).json(&json!({"requests": edits}))
            }
            CreateSheet => http.post(sheets).json(&json!({"properties": {"title": title()?}})),
            Sheet | WriteCells => {
                let id = id()?;
                if tool == Sheet && args["range"].is_null() {
                    http.get(endpoint(sheets, &[id])?)
                } else {
                    let range = segment(text(args, "range")?, "A1 range")?;
                    let url = endpoint(sheets, &[id, "values", range])?;
                    if tool == Sheet {
                        http.get(url)
                    } else {
                        let rows = args["values"].as_array().ok_or("Missing rows of values.")?;
                        http.put(url).query(&[("valueInputOption", "RAW")]).json(&json!({"values": rows}))
                    }
                }
            }
        };
        api.json(req).await
    }
}

/// `req` continuing from the `page_token` a previous page gave.
fn paged(req: RequestBuilder, args: &Value) -> RequestBuilder {
    match args["page_token"].as_str().filter(|p| !p.is_empty()) {
        Some(token) => req.query(&[("pageToken", token)]),
        None => req,
    }
}

fn file_id(s: &str) -> Result<&str, String> {
    if s.is_empty() || s.len() > 256 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Invalid Google file or message ID.".into());
    }
    Ok(s)
}

/// Gmail's full message is a tree of MIME parts with base64url-encoded bodies.
fn read_message(message: &Value) -> Value {
    use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
    let payload = &message["payload"];
    let mut plain = Vec::new();
    let mut html = Vec::new();
    let mut parts = vec![payload];
    while let Some(part) = parts.pop() {
        if part["filename"].as_str().is_some_and(|name| !name.is_empty()) {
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
            && let Ok(bytes) = URL_SAFE_NO_PAD.decode(data).or_else(|_| URL_SAFE.decode(data))
        {
            target.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    let headers: Vec<_> = payload["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| h["name"].as_str().is_some_and(|n| ["From", "To", "Cc", "Date", "Subject"].iter().any(|f| n.eq_ignore_ascii_case(f))))
        .collect();
    let text = if plain.is_empty() { html.join("\n") } else { plain.join("\n") };
    json!({"id":message["id"],"threadId":message["threadId"],"headers":headers,"snippet":message["snippet"],"text":text})
}

fn search_files(api: &Api<'_>, args: &Value, access: GoogleAccess) -> RequestBuilder {
    let drive = &api.integrations.google_apis.drive;
    let mut filters = vec!["trashed = false".to_string()];
    let drive_on = access.level(GoogleService::Drive) != Access::Off;
    if let Some(q) = args["query"].as_str().filter(|s| !s.is_empty()) {
        let literal = q.replace('\\', "\\\\").replace('\'', "\\'");
        let field = if drive_on { "fullText" } else { "name" };
        filters.push(format!("{field} contains '{literal}'"));
    }
    // With Drive, every file but the types switched off; without it,
    // only the types switched on.
    let typed = GoogleService::ALL.into_iter().filter_map(|s| Some((s.drive_mime()?, access.level(s) != Access::Off)));
    if drive_on {
        filters.extend(typed.filter(|(_, on)| !on).map(|(mime, _)| format!("mimeType != '{mime}'")));
    } else {
        let formats: Vec<_> = typed.filter(|(_, on)| *on).map(|(mime, _)| format!("mimeType = '{mime}'")).collect();
        filters.push(format!("({})", formats.join(" or ")));
    }
    let req = api.http.get(format!("{drive}/files")).query(&[
        ("q", filters.join(" and ")),
        ("orderBy", "modifiedTime desc".into()),
        ("fields", "nextPageToken,files(id,name,mimeType,webViewLink,modifiedTime)".into()),
        ("pageSize", "50".into()),
        ("supportsAllDrives", "true".into()),
        ("includeItemsFromAllDrives", "true".into()),
    ]);
    paged(req, args)
}

async fn read_file(api: &Api<'_>, id: &str, access: GoogleAccess) -> Result<Value, CallError> {
    let base = format!("{}/files/{}", api.integrations.google_apis.drive, id);
    let meta = api.json(api.http.get(&base).query(&[("fields", "name,mimeType"), ("supportsAllDrives", "true")])).await?;
    let mime = meta["mimeType"].as_str().unwrap_or("");
    let service = GoogleService::of_drive_mime(mime);
    if service.is_some_and(|s| access.level(s) == Access::Off) {
        return Err("Reading this Google file type is off for this space.".into());
    }
    // Google's own documents are exported as text; other files are read as they are.
    let req = match service {
        Some(GoogleService::Docs) => api.http.get(format!("{base}/export")).query(&[("mimeType", "text/plain")]),
        Some(GoogleService::Sheets) => api.http.get(format!("{base}/export")).query(&[("mimeType", "text/csv")]),
        _ => api.http.get(base).query(&[("alt", "media"), ("supportsAllDrives", "true")]),
    };
    let data = api.bytes(req).await?;
    Ok(match String::from_utf8(data) {
        Ok(content) => json!({"name":meta["name"],"text":content}),
        Err(e) => json!({"name":meta["name"],"base64":STANDARD.encode(e.as_bytes())}),
    })
}

async fn upload_file(api: &Api<'_>, args: &Value, space: ResolvedSpace) -> Result<RequestBuilder, String> {
    let path = text(args, "path")?.to_owned();
    let (filename, bytes) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let repo = osom_spaces::Space::open(&space.dir).map_err(|e| e.to_string())?;
        let file = repo.read_committed(&path, MAX_UPLOAD).map_err(|e| e.to_string())?;
        Ok((path.rsplit('/').next().unwrap_or(&path).to_owned(), file.bytes))
    })
    .await
    .map_err(|_| "Could not read the space file.")??;
    let mime = args["mime_type"].as_str().unwrap_or("application/octet-stream");
    if mime.is_empty() || !mime.bytes().all(|b| b.is_ascii_alphanumeric() || b"/.+-_".contains(&b)) {
        return Err("Invalid MIME type.".into());
    }
    let mut metadata = json!({"name":filename,"mimeType":mime});
    if let Some(folder) = args["folder_id"].as_str() {
        metadata["parents"] = json!([file_id(folder)?]);
    }
    let boundary = format!("osom_{:032x}", rand::random::<u128>());
    let mut body = format!(
        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: {mime}\r\n\r\n"
    )
    .into_bytes();
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    Ok(api
        .http
        .post(&api.integrations.google_apis.upload)
        .query(&[("uploadType", "multipart"), ("supportsAllDrives", "true"), ("fields", "id,name,webViewLink")])
        .header("Content-Type", format!("multipart/related; boundary={boundary}"))
        .body(body))
}
