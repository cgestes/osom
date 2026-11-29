//! `/api/spaces`: offline-first clients read and edit the spaces, backed by
//! git (see `osom-spaces` and `docs/spaces-protocol.md`).
//!
//! Every route takes the client's ZeroClaw device token, which ZeroClaw
//! checks. A client keeps its own copy and an outbox: it sends each edit
//! with the commit it started from and a unique `change_id`, and catches up
//! with `changes`.

use std::convert::Infallible;
use std::time::Duration;

use axum::{
    Json,
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event as SseEvent, KeepAlive, Sse},
    },
};
use base64::Engine;
use futures_util::{StreamExt, stream};
use osom_spaces::{Author, CommitRequest, Edit, Error as SpaceError, Space};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::AppState;
use crate::committer;
use crate::config::{ResolvedSpace, SpaceConfig, is_safe_relative};
use crate::zeroclaw::TokenCheck;

/// Largest commit body: a handful of documents and attachments.
pub const COMMIT_BODY_CEILING_BYTES: usize = 32 * 1024 * 1024;

/// An event stream ends after this long; the client reconnects, which
/// checks its token again, and catches up with `changes`.
const EVENTS_LIFETIME: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Serialize)]
pub struct SpaceInfo {
    pub id: String,
    pub agent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_agent: Option<String>,
    pub title: String,
    pub enabled: bool,
    /// Current commit; `None` when the folder is not in a git repository.
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ListSpacesQuery {
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateSpaceBody {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Agent alias that owns the space (defaults to `id`; created if missing).
    #[serde(default)]
    pub agent: Option<String>,
    /// Review agent alias (defaults to `scribe-<id>`; `""` for none).
    #[serde(default)]
    pub review_agent: Option<String>,
    /// Folder relative to the owning agent's workspace (defaults to `"."`).
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSpaceBody {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub review_agent: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct FileQuery {
    pub path: String,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ChangesQuery {
    #[serde(default)]
    pub since: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct HistoryQuery {
    pub path: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CommitBody {
    pub change_id: String,
    #[serde(default)]
    pub base: Option<String>,
    /// Shown as the git author, e.g. `Margin (MacBook)`.
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    pub changes: Vec<ChangeBody>,
}

#[derive(Debug, Deserialize)]
pub struct ChangeBody {
    pub path: String,
    /// UTF-8 text.
    #[serde(default)]
    pub content: Option<String>,
    /// Bytes, base64 (standard alphabet).
    #[serde(default)]
    pub content_b64: Option<String>,
    #[serde(default)]
    pub delete: bool,
}

fn error_json(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn error_response(e: &SpaceError) -> Response {
    let status = match e {
        SpaceError::InvalidPath(_) | SpaceError::InvalidChangeId(_) | SpaceError::Invalid(_) => {
            StatusCode::BAD_REQUEST
        }
        SpaceError::Absent { .. } => StatusCode::NOT_FOUND,
        // Not "no such file": a client must never take these for a free path.
        SpaceError::UnknownCommit(_) | SpaceError::NotAFile { .. } => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        SpaceError::DiskFull { .. } => StatusCode::INSUFFICIENT_STORAGE,
        SpaceError::Busy(_) => StatusCode::SERVICE_UNAVAILABLE,
        SpaceError::NotARepo(_) => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        eprintln!("osom-server: spaces request failed: {e}");
    }
    let mut response = error_json(status, e.to_string());
    if let SpaceError::Absent { commit, .. } = e
        && let Err(e) = insert_commit(&mut response, commit)
    {
        return error_response(&e);
    }
    response
}

fn not_declared(id: &str) -> Response {
    error_json(StatusCode::NOT_FOUND, format!("no space '{id}'"))
}

/// Run blocking engine work off the async runtime.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, SpaceError> + Send + 'static,
) -> Result<T, SpaceError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| SpaceError::Invalid(format!("worker stopped: {e}")))?
}

/// The bearer token of a request, `""` when it has none.
fn bearer(headers: &HeaderMap) -> String {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

/// Let the request in if ZeroClaw accepts its token; returns the token.
pub async fn authorize(state: &AppState, headers: &HeaderMap) -> Result<String, Box<Response>> {
    let token = bearer(headers);
    let Some(zc) = state.auth.as_ref() else {
        return Ok(token);
    };
    match zc.check_token(&token).await {
        TokenCheck::Accepted => Ok(token),
        TokenCheck::Refused => Err(Box::new(error_json(
            StatusCode::UNAUTHORIZED,
            "ZeroClaw does not accept this token: pair this device again",
        ))),
        TokenCheck::Unavailable(why) => Err(Box::new(error_json(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("cannot check the token with ZeroClaw: {why}"),
        ))),
    }
}

/// Open space `id` as configured now; any failure is the response.
async fn open_space(state: &AppState, id: &str) -> Result<Space, Box<Response>> {
    let resolved = ResolvedSpace::resolve(&state.config.get(), &state.workspaces, id)
        .ok_or_else(|| Box::new(not_declared(id)))?;
    let bus = state.bus.clone();
    blocking(move || committer::open(&resolved, &bus))
        .await
        .map_err(|e| Box::new(error_response(&e)))
}

/// Authenticate, then [`open_space`].
async fn open(state: &AppState, headers: &HeaderMap, id: &str) -> Result<Space, Box<Response>> {
    authorize(state, headers).await?;
    open_space(state, id).await
}

/// Space ids and agent aliases are lowercase slugs (1..=64 chars of
/// `[a-z0-9_-]`, starting with a letter or digit): safe as config keys, URL
/// segments and folder names.
fn is_valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// ZeroClaw's rule for a new alias (`validate_alias_key`): 1-63 lowercase
/// letters, digits and single underscores, starting and ending with a letter
/// or digit. No hyphens: `PATCH /api/config` refuses to create them.
fn is_zeroclaw_alias(alias: &str) -> bool {
    let b = alias.as_bytes();
    (1..=63).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && !alias.contains("__")
        && b.iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// The agent alias a space id gives by default: `family-home` → `family_home`.
pub fn alias_for(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// A new agent must suit ZeroClaw's alias rule.
fn check_new_alias(alias: &str, field: &str) -> Result<(), Box<Response>> {
    if is_zeroclaw_alias(alias) {
        return Ok(());
    }
    Err(Box::new(error_json(
        StatusCode::BAD_REQUEST,
        format!(
            "{field} '{alias}' would be a new ZeroClaw agent, and ZeroClaw aliases use \
             lowercase letters, digits and single underscores: try '{}'",
            alias_for(alias)
        ),
    )))
}

fn validate_agent_alias(alias: &str, field: &str) -> Result<(), Box<Response>> {
    if !is_valid_id(alias) || alias == "default" {
        return Err(Box::new(error_json(
            StatusCode::BAD_REQUEST,
            format!("invalid {field} alias '{alias}'"),
        )));
    }
    Ok(())
}

fn space_info(
    id: &str,
    space: &SpaceConfig,
    head: Option<String>,
    error: Option<String>,
) -> SpaceInfo {
    SpaceInfo {
        id: id.to_string(),
        agent: space.agent.clone(),
        review_agent: (!space.review_agent.is_empty()).then(|| space.review_agent.clone()),
        title: if space.title.is_empty() {
            id.to_string()
        } else {
            space.title.clone()
        },
        enabled: space.enabled,
        head,
        error,
    }
}

/// The head of `resolved`, or why it can't be read.
async fn head_of(
    state: &AppState,
    resolved: Option<ResolvedSpace>,
) -> (Option<String>, Option<String>) {
    let Some(resolved) = resolved else {
        return (
            None,
            Some("space needs `agent` and a `path` inside its workspace".into()),
        );
    };
    let bus = state.bus.clone();
    match blocking(move || committer::open(&resolved, &bus)?.head()).await {
        Ok(h) => (Some(h), None),
        Err(e) => (None, Some(e.to_string())),
    }
}

/// `GET /api/spaces?include_archived=false`
pub async fn handle_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListSpacesQuery>,
) -> Response {
    if let Err(r) = authorize(&state, &headers).await {
        return *r;
    }
    let config = state.config.get();
    let mut out = Vec::new();
    for (id, space) in &config.spaces {
        if !(q.include_archived || space.enabled) {
            continue;
        }
        let mut info = space_info(id, space, None, None);
        if space.enabled {
            let resolved = ResolvedSpace::resolve(&config, &state.workspaces, id);
            (info.head, info.error) = head_of(&state, resolved).await;
        }
        out.push(info);
    }
    Json(out).into_response()
}

/// JSON Patch operations that create agent `alias` in ZeroClaw, inheriting
/// only the model, runtime and risk profiles of `donor` (no channels, cron
/// jobs or bundles), with its workspace at `workspace` when given.
///
/// ZeroClaw's `PATCH /api/config` adds a new alias through its fields
/// (`/agents/<alias>/enabled`); it refuses a whole object at `/agents/<alias>`.
fn new_agent_ops(
    alias: &str,
    donor: Option<&toml::Table>,
    workspace: Option<&std::path::Path>,
) -> Vec<Value> {
    let add = |field: &str, value: Value| json!({ "op": "add", "path": format!("/agents/{alias}/{field}"), "value": value });
    let mut ops = vec![add("enabled", Value::Bool(true))];
    for key in ["model_provider", "runtime_profile", "risk_profile"] {
        if let Some(value) = donor.and_then(|d| d.get(key))
            && let Ok(value) = serde_json::to_value(value)
        {
            ops.push(add(key, value));
        }
    }
    if let Some(ws) = workspace {
        ops.push(add(
            "workspace/path",
            Value::String(ws.display().to_string()),
        ));
    }
    ops
}

/// `POST /api/spaces`: create a space: its agents in ZeroClaw if missing
/// (with the client's own token, so ZeroClaw decides), its git repository,
/// then its entry here.
pub async fn handle_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateSpaceBody>,
) -> Response {
    let token = match authorize(&state, &headers).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let id = body.id.trim().to_string();
    if !is_valid_id(&id) || id == "default" {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid space id: use 1-64 lowercase letters, digits, '-' or '_'",
        );
    }
    let trimmed = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let title = trimmed(body.title.as_deref()).unwrap_or_else(|| id.clone());
    let agent = trimmed(body.agent.as_deref()).unwrap_or_else(|| alias_for(&id));
    if let Err(r) = validate_agent_alias(&agent, "agent") {
        return *r;
    }
    let review_agent = match body.review_agent.as_deref() {
        Some(raw) => raw.trim().to_string(),
        None => format!("scribe_{}", alias_for(&id)),
    };
    if !review_agent.is_empty()
        && let Err(r) = validate_agent_alias(&review_agent, "review_agent")
    {
        return *r;
    }
    let path = trimmed(body.path.as_deref()).unwrap_or_else(|| ".".into());
    if !is_safe_relative(&path) {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid space path: it must stay inside the agent's workspace",
        );
    }
    if state.config.get().spaces.contains_key(&id) {
        return error_json(StatusCode::CONFLICT, format!("space '{id}' already exists"));
    }

    // Agents ZeroClaw doesn't know yet. The review agent works in the owner's
    // workspace, so it can read the space.
    let workspaces = &state.workspaces;
    let donor = workspaces.first_enabled_agent();
    let agent_workspace = workspaces.agent_workspace(&agent);
    let mut ops = Vec::new();
    if workspaces.agent(&agent).is_none() {
        if let Err(r) = check_new_alias(&agent, "agent") {
            return *r;
        }
        ops.extend(new_agent_ops(&agent, donor.as_ref(), None));
    }
    if !review_agent.is_empty() && workspaces.agent(&review_agent).is_none() {
        if let Err(r) = check_new_alias(&review_agent, "review_agent") {
            return *r;
        }
        ops.extend(new_agent_ops(
            &review_agent,
            donor.as_ref(),
            Some(&agent_workspace),
        ));
    }
    if !ops.is_empty() {
        let Some(zc) = state.zeroclaw.as_ref() else {
            return error_json(
                StatusCode::SERVICE_UNAVAILABLE,
                "creating the space's agents needs ZeroClaw",
            );
        };
        if let Err((status, msg)) = zc.patch_config(&token, &Value::Array(ops)).await {
            let status = if status.is_client_error() || status.is_server_error() {
                status
            } else {
                StatusCode::BAD_GATEWAY
            };
            return error_json(status, format!("ZeroClaw refused the new agents: {msg}"));
        }
    }

    let dir = agent_workspace.join(&path);
    let init_title = title.clone();
    let author = Author::agent(&agent);
    let head = match blocking(move || osom_spaces::init_space(&dir, &init_title, &author)).await {
        Ok(h) => h,
        Err(e) => return error_response(&e),
    };

    let space = SpaceConfig {
        enabled: true,
        agent,
        review_agent,
        path,
        title,
    };
    let saved = state
        .config
        .update(|c| {
            if c.spaces.contains_key(&id) {
                return Err(format!("space '{id}' already exists"));
            }
            c.spaces.insert(id.clone(), space.clone());
            Ok(())
        })
        .await;
    if let Err(e) = saved {
        return error_json(StatusCode::CONFLICT, e);
    }
    (
        StatusCode::CREATED,
        Json(space_info(&id, &space, Some(head), None)),
    )
        .into_response()
}

/// `PATCH /api/spaces/{id}`: change the title or review agent, or archive or
/// restore (`enabled`).
pub async fn handle_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSpaceBody>,
) -> Response {
    if let Err(r) = authorize(&state, &headers).await {
        return *r;
    }
    if let Some(title) = &body.title
        && title.trim().is_empty()
    {
        return error_json(StatusCode::BAD_REQUEST, "title cannot be empty");
    }
    if let Some(review_agent) = &body.review_agent {
        let trimmed = review_agent.trim();
        if !trimmed.is_empty()
            && let Err(r) = validate_agent_alias(trimmed, "review_agent")
        {
            return *r;
        }
    }
    let updated = state
        .config
        .update(|c| {
            let Some(space) = c.spaces.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(title) = &body.title {
                space.title = title.trim().to_string();
            }
            if let Some(review_agent) = &body.review_agent {
                space.review_agent = review_agent.trim().to_string();
            }
            if let Some(enabled) = body.enabled {
                space.enabled = enabled;
            }
            Ok(Some(space.clone()))
        })
        .await;
    let space = match updated {
        Ok(Some(space)) => space,
        Ok(None) => return not_declared(&id),
        Err(e) => return error_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let (head, error) = if space.enabled {
        let resolved = ResolvedSpace::resolve(&state.config.get(), &state.workspaces, &id);
        head_of(&state, resolved).await
    } else {
        (None, None)
    };
    Json(space_info(&id, &space, head, error)).into_response()
}

/// `DELETE /api/spaces/{id}`: archive a space; its repository stays.
pub async fn handle_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(r) = authorize(&state, &headers).await {
        return *r;
    }
    let archived = state
        .config
        .update(|c| match c.spaces.get_mut(&id) {
            Some(space) => {
                space.enabled = false;
                Ok(true)
            }
            None => Ok(false),
        })
        .await;
    match archived {
        Ok(true) => Json(json!({ "id": id, "archived": true })).into_response(),
        Ok(false) => not_declared(&id),
        Err(e) => error_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// `GET /api/spaces/{id}/tree`
pub async fn handle_tree(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    match blocking(move || space.tree()).await {
        Ok(tree) => Json(tree).into_response(),
        Err(e) => error_response(&e),
    }
}

/// `GET /api/spaces/{id}/file?path=<rel>&at=<commit>`: raw bytes, with the
/// blob (`ETag`) and the commit they were read at (`X-Commit`; HEAD without
/// `at`). A missing file's 404 carries `X-Commit` too: the commit it is
/// absent at, so a client can send a new file on it.
pub async fn handle_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<FileQuery>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let file = match blocking(move || space.read(&q.path, q.at.as_deref())).await {
        Ok(f) => f,
        Err(e) => return error_response(&e),
    };
    let mut response = Response::new(Body::from(file.bytes));
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(&file.path)),
    );
    if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", file.blob)) {
        h.insert(header::ETAG, v);
    }
    if let Err(e) = insert_commit(&mut response, &file.commit) {
        return error_response(&e);
    }
    response
}

/// `X-Commit`: the commit a file was read at, or found absent at.
fn insert_commit(response: &mut Response, commit: &str) -> Result<(), SpaceError> {
    let value = HeaderValue::from_str(commit).map_err(|e| {
        SpaceError::Io(std::io::Error::other(format!(
            "commit '{commit}' is not a header value: {e}"
        )))
    })?;
    response.headers_mut().insert("x-commit", value);
    Ok(())
}

fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("txt" | "csv" | "tsv" | "yml" | "yaml" | "toml") => "text/plain; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// `GET /api/spaces/{id}/changes?since=<commit>`
pub async fn handle_changes(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<ChangesQuery>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    match blocking(move || space.changes(q.since.as_deref())).await {
        Ok(c) => Json(c).into_response(),
        Err(e) => error_response(&e),
    }
}

/// `GET /api/spaces/{id}/history?path=<rel>&limit=<n>`
pub async fn handle_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HistoryQuery>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let limit = q.limit.unwrap_or(50);
    match blocking(move || space.history(&q.path, limit)).await {
        Ok(h) => Json(h).into_response(),
        Err(e) => error_response(&e),
    }
}

/// `POST /api/spaces/{id}/commits`
pub async fn handle_commit(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CommitBody>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let mut edits = Vec::with_capacity(body.changes.len());
    for c in body.changes {
        let content = if c.delete {
            None
        } else if let Some(text) = c.content {
            Some(text.into_bytes())
        } else if let Some(b64) = c.content_b64 {
            match base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()) {
                Ok(bytes) => Some(bytes),
                Err(e) => {
                    return error_response(&SpaceError::Invalid(format!(
                        "{}: content_b64 is not base64: {e}",
                        c.path
                    )));
                }
            }
        } else {
            return error_response(&SpaceError::Invalid(format!(
                "{}: give `content`, `content_b64` or `delete: true`",
                c.path
            )));
        };
        edits.push(Edit {
            path: c.path,
            content,
        });
    }
    let name = body
        .author
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "device".to_string());
    let email = format!("{}@devices.zeroclaw.invalid", slug(&name));
    let req = CommitRequest {
        change_id: body.change_id,
        base: body.base,
        author: Author::new(name, email),
        message: body
            .message
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| "Edit".to_string()),
        edits,
    };
    match blocking(move || space.commit(&req)).await {
        Ok(result) => {
            if !result.conflicts.is_empty() {
                eprintln!(
                    "osom-server: space {id}: merged a commit with {} overlapping edit(s)",
                    result.conflicts.len()
                );
            }
            Json(result).into_response()
        }
        Err(e) => error_response(&e),
    }
}

/// `GET /api/spaces/{id}/events`: SSE, one `commit` event per commit that
/// touched the space, with space-relative paths. The first event carries the
/// current head so a client can tell whether it missed anything. The stream
/// ends when the subscriber falls behind and after [`EVENTS_LIFETIME`]; the
/// client reconnects and catches up with `changes`.
pub async fn handle_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let space = match open(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    // Subscribe before reading the head, so nothing falls in between.
    let rx = state.bus.subscribe();
    let first = {
        let space = space.clone();
        match blocking(move || space.head()).await {
            Ok(head) => json!({ "head": head, "paths": [], "author": "" }),
            Err(e) => return error_response(&e),
        }
    };
    let top = space.repo().top().to_path_buf();
    let hello = stream::once(async move {
        Ok::<_, Infallible>(SseEvent::default().event("head").data(first.to_string()))
    });
    // A lagged subscriber missed commits: end the stream rather than skip.
    let events = stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Ok(event) => Some((event, rx)),
            Err(broadcast::error::RecvError::Lagged(_) | broadcast::error::RecvError::Closed) => {
                None
            }
        }
    });
    let commits = events.filter_map(move |event| {
        let out = (event.repo == top)
            .then(|| {
                let paths: Vec<&str> = event
                    .paths
                    .iter()
                    .filter_map(|p| space.relative(p))
                    .collect();
                (!paths.is_empty()).then(|| {
                    let data =
                        json!({ "head": event.head, "paths": paths, "author": event.author });
                    Ok::<_, Infallible>(SseEvent::default().event("commit").data(data.to_string()))
                })
            })
            .flatten();
        std::future::ready(out)
    });
    let stream = hello
        .chain(commits)
        .take_until(tokio::time::sleep(EVENTS_LIFETIME));
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "device".into() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_follow_the_extension() {
        assert_eq!(
            content_type("car/README.md"),
            "text/markdown; charset=utf-8"
        );
        assert_eq!(content_type("x.JSON"), "application/json");
        assert_eq!(content_type("Makefile"), "application/octet-stream");
    }

    #[test]
    fn device_emails_are_slugs() {
        assert_eq!(slug("Margin (MacBook)"), "margin-macbook");
        assert_eq!(slug("!!"), "device");
    }

    #[test]
    fn new_agents_follow_zeroclaws_alias_rule() {
        assert_eq!(alias_for("family-home"), "family_home");
        assert_eq!(alias_for("climbing"), "climbing");
        assert_eq!(alias_for("a--b_"), "a_b");
        for ok in ["luc", "scribe_family_home", "a1", "x"] {
            assert!(is_zeroclaw_alias(ok), "{ok}");
        }
        for bad in [
            "scribe-family",
            "_x",
            "x_",
            "a__b",
            "Upper",
            "",
            &"a".repeat(64),
        ] {
            assert!(!is_zeroclaw_alias(bad), "{bad}");
        }
    }

    #[test]
    fn a_new_agent_inherits_only_the_donors_profiles() {
        let donor: toml::Table =
            "model_provider = \"anthropic.main\"\nrisk_profile = \"default\"\n\
                                  channels = [\"telegram.home\"]\n"
                .parse()
                .expect("toml");
        let ops = new_agent_ops("climbing", Some(&donor), Some(std::path::Path::new("/w")));
        assert_eq!(
            ops,
            vec![
                json!({"op": "add", "path": "/agents/climbing/enabled", "value": true}),
                json!({"op": "add", "path": "/agents/climbing/model_provider", "value": "anthropic.main"}),
                json!({"op": "add", "path": "/agents/climbing/risk_profile", "value": "default"}),
                json!({"op": "add", "path": "/agents/climbing/workspace/path", "value": "/w"}),
            ]
        );
    }

    #[test]
    fn engine_errors_map_to_http_statuses() {
        let status = |e: SpaceError| error_response(&e).status();
        assert_eq!(
            status(SpaceError::InvalidPath("../x".into())),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            status(SpaceError::UnknownCommit("a".into())),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            status(SpaceError::Absent {
                path: "a".into(),
                commit: "c".into()
            }),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            status(SpaceError::NotAFile {
                path: "a".into(),
                why: "it is a folder".into()
            }),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            status(SpaceError::DiskFull {
                available: 1,
                needed: 2
            }),
            StatusCode::INSUFFICIENT_STORAGE
        );
        assert_eq!(
            status(SpaceError::Busy("x".into())),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}
