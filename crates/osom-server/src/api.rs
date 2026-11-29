//! `/api/spaces`: offline-first clients read and edit the spaces, backed by
//! git (see `osom-spaces` and `docs/spaces-protocol.md`).
//!
//! Every route takes the client's ZeroClaw device token, which ZeroClaw
//! checks before the request is read ([`require_token`]). A client keeps its
//! own copy and an outbox: it sends each edit with the commit it started
//! from and a unique `change_id`, and catches up with `changes`.

use std::convert::Infallible;
use std::time::Duration;

use axum::{
    Extension, Json,
    body::Body,
    extract::{Path as AxumPath, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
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
use crate::config::{ResolvedSpace, ServerConfig, SpaceConfig, is_safe_relative};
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
    /// Set when `POST /api/spaces` cloned the space from its `git_url`, so a
    /// client can tell an import from a server that ignored the URL.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
}

#[derive(Debug, Deserialize, Default)]
pub struct ListSpacesQuery {
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateSpaceBody {
    #[serde(default)]
    pub connections: osom_integrations::ConnectionChoices,
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Agent alias that owns the space (defaults to the id with `_` for
    /// `-`; created if missing).
    #[serde(default)]
    pub agent: Option<String>,
    /// Review agent alias (defaults to `scribe_<id>`, `_` for `-`; `""` for
    /// none).
    #[serde(default)]
    pub review_agent: Option<String>,
    /// Folder relative to the owning agent's workspace (defaults to `"."`).
    #[serde(default)]
    pub path: Option<String>,
    /// Optional remote git repository URL to clone instead of scaffolding an
    /// empty space (`https://`, `http://`, `ssh://`, or `user@host:path`).
    #[serde(default)]
    pub git_url: Option<String>,
    /// Optional git branch to check out when cloning `git_url`.
    #[serde(default)]
    pub branch: Option<String>,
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

/// An error answer, so handlers can use `?`: engine errors become their
/// HTTP status.
#[derive(Debug)]
pub struct ApiError(Box<Response>);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        *self.0
    }
}

impl From<SpaceError> for ApiError {
    fn from(e: SpaceError) -> Self {
        Self(Box::new(error_response(&e)))
    }
}

pub(crate) type ApiResult<T = Response> = Result<T, ApiError>;

fn error_json(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

pub(crate) fn fail(status: StatusCode, msg: impl Into<String>) -> ApiError {
    ApiError(Box::new(error_json(status, msg)))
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
    if let SpaceError::Absent { commit, .. } = e {
        insert_commit(&mut response, commit);
    }
    response
}

fn not_declared(id: &str) -> ApiError {
    fail(StatusCode::NOT_FOUND, format!("no space '{id}'"))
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

/// The client's ZeroClaw token, once ZeroClaw accepted it.
#[derive(Clone)]
pub struct Token(pub String);

/// Middleware on every spaces route: the request goes on only if ZeroClaw
/// accepts its token, before any handler or body extractor runs. Without a
/// ZeroClaw (`AppState::zeroclaw` is `None`) every request goes on.
pub async fn require_token(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = bearer(req.headers());
    if let Some(zc) = &state.zeroclaw {
        match zc.check_token(&token).await {
            TokenCheck::Accepted => {}
            TokenCheck::Refused => {
                return error_json(
                    StatusCode::UNAUTHORIZED,
                    "ZeroClaw does not accept this token: pair this device again",
                );
            }
            TokenCheck::Unavailable(why) => {
                return error_json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("cannot check the token with ZeroClaw: {why}"),
                );
            }
        }
    }
    req.extensions_mut().insert(Token(token));
    next.run(req).await
}

/// Open space `id` as configured now.
async fn open_space(state: &AppState, id: &str) -> ApiResult<Space> {
    let resolved = ResolvedSpace::resolve(&state.config.get(), &state.workspaces, id)
        .ok_or_else(|| not_declared(id))?;
    let bus = state.bus.clone();
    Ok(blocking(move || committer::open(&resolved, &bus)).await?)
}

/// Space ids and agent aliases are lowercase slugs (1..=64 chars of
/// `[a-z0-9_-]`, starting with a letter or digit): safe as config keys, URL
/// segments and folder names.
pub(crate) fn is_valid_id(id: &str) -> bool {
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

/// The agent alias a space id gives by default: `family-home` →
/// `family_home`. `osom_hub::default_agent_alias` is the same rule for the
/// UI's preview; keep the two in step.
pub fn alias_for(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    fit_alias(out)
}

/// `alias` cut to ZeroClaw's 63-character limit, with no trailing `_`.
fn fit_alias(mut alias: String) -> String {
    alias.truncate(63);
    alias.trim_end_matches('_').to_string()
}

/// `dir` without `.` components, to compare folders.
fn plain(dir: &std::path::Path) -> std::path::PathBuf {
    dir.components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect()
}

/// A new agent must suit ZeroClaw's alias rule.
fn check_new_alias(alias: &str, field: &str) -> ApiResult<()> {
    if is_zeroclaw_alias(alias) {
        return Ok(());
    }
    Err(fail(
        StatusCode::BAD_REQUEST,
        format!(
            "{field} '{alias}' would be a new ZeroClaw agent, and ZeroClaw aliases use \
             lowercase letters, digits and single underscores: try '{}'",
            alias_for(alias)
        ),
    ))
}

fn validate_agent_alias(alias: &str, field: &str) -> ApiResult<()> {
    if !is_valid_id(alias) || alias == "default" {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            format!("invalid {field} alias '{alias}'"),
        ));
    }
    Ok(())
}

fn space_info(id: &str, space: &SpaceConfig, head: Option<String>) -> SpaceInfo {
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
        error: None,
        imported: false,
    }
}

/// What a client sees of space `id`: an enabled space with its head, or why
/// that can't be read.
async fn space_info_now(
    state: &AppState,
    config: &ServerConfig,
    id: &str,
    space: &SpaceConfig,
) -> SpaceInfo {
    let mut info = space_info(id, space, None);
    if !space.enabled {
        return info;
    }
    let Some(resolved) = ResolvedSpace::resolve(config, &state.workspaces, id) else {
        info.error = Some("space needs `agent` and a `path` inside its workspace".into());
        return info;
    };
    let bus = state.bus.clone();
    match blocking(move || committer::open(&resolved, &bus)?.head()).await {
        Ok(h) => info.head = Some(h),
        Err(e) => info.error = Some(e.to_string()),
    }
    info
}

/// `GET /api/spaces?include_archived=false`
pub async fn handle_list(
    State(state): State<AppState>,
    Query(q): Query<ListSpacesQuery>,
) -> Json<Vec<SpaceInfo>> {
    let config = state.config.get();
    let infos = config
        .spaces
        .iter()
        .filter(|(_, space)| q.include_archived || space.enabled)
        .map(|(id, space)| space_info_now(&state, &config, id, space));
    Json(futures_util::future::join_all(infos).await)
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

/// The longest an import may spend cloning; clients wait longer
/// (`osom_hub::CREATE_SPACE_TIMEOUT`).
const MAX_CLONE_TIME: Duration = Duration::from_secs(300);

/// `POST /api/spaces`: create a space: its agents in ZeroClaw if missing
/// (with the client's own token, so ZeroClaw decides), its git repository,
/// then its entry here. It runs to the end even if the client goes away, so
/// a slow import still either registers its space or removes its clone.
pub async fn handle_create(
    State(state): State<AppState>,
    Extension(Token(token)): Extension<Token>,
    Json(body): Json<CreateSpaceBody>,
) -> ApiResult {
    tokio::spawn(create_space(state, token, body))
        .await
        .map_err(|e| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("creating the space stopped: {e}"),
            )
        })?
}

/// Why an import failed: the repository's or the URL's doing, not the server's.
fn clone_failure(e: SpaceError) -> ApiError {
    match e {
        SpaceError::Git { stderr, .. } => {
            let reason = stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("git clone failed");
            fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("could not clone the repository: {}", reason.trim()),
            )
        }
        SpaceError::Timeout(_) => fail(
            StatusCode::GATEWAY_TIMEOUT,
            "cloning the repository took too long",
        ),
        e => e.into(),
    }
}

/// Remove a folder off the async workers: a clone can hold many files.
async fn remove_dir(dir: std::path::PathBuf) {
    let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir)).await;
}

async fn create_space(state: AppState, token: String, body: CreateSpaceBody) -> ApiResult {
    let id = body.id.trim().to_string();
    if !is_valid_id(&id) || id == "default" {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "invalid space id: use 1-64 lowercase letters, digits, '-' or '_'",
        ));
    }
    let trimmed = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let title = trimmed(body.title.as_deref()).unwrap_or_else(|| id.clone());
    let agent = trimmed(body.agent.as_deref()).unwrap_or_else(|| alias_for(&id));
    validate_agent_alias(&agent, "agent")?;
    let review_agent = match body.review_agent.as_deref() {
        Some(raw) => raw.trim().to_string(),
        None => fit_alias(format!("scribe_{}", alias_for(&id))),
    };
    if !review_agent.is_empty() {
        validate_agent_alias(&review_agent, "review_agent")?;
    }
    let path = trimmed(body.path.as_deref()).unwrap_or_else(|| ".".into());
    if !is_safe_relative(&path) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "invalid space path: it must stay inside the agent's workspace",
        ));
    }
    let git_url = trimmed(body.git_url.as_deref());
    let branch = trimmed(body.branch.as_deref());
    if let Some(ref url) = git_url {
        osom_spaces::validate_remote_url(url)
            .map_err(|e| fail(StatusCode::BAD_REQUEST, e.to_string()))?;
    } else if branch.is_some() {
        return Err(fail(StatusCode::BAD_REQUEST, "branch requires git_url"));
    }
    if let Some(ref b) = branch {
        osom_spaces::validate_git_branch(b)
            .map_err(|e| fail(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    let config = state.config.get();
    if config.spaces.contains_key(&id) {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("space '{id}' already exists"),
        ));
    }
    // Two ids can give one agent (`family-home`, `family_home`): never let a
    // new space share another's folder, archived or not.
    let workspaces = &state.workspaces;
    let agent_workspace = workspaces.agent_workspace(&agent);
    let dir = agent_workspace.join(&path);
    if let Some((other, _)) = config.spaces.iter().find(|(_, s)| {
        plain(&workspaces.agent_workspace(&s.agent).join(s.path.trim())) == plain(&dir)
    }) {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("space '{other}' already lives in that folder: give another agent or path"),
        ));
    }

    // Agents ZeroClaw doesn't know yet. The review agent works in the owner's
    // workspace, so it can read the space.
    let donor = workspaces.first_enabled_agent();
    let mut ops = Vec::new();
    if workspaces.agent(&agent).is_none() {
        check_new_alias(&agent, "agent")?;
        ops.extend(new_agent_ops(&agent, donor.as_ref(), None));
    }
    if !review_agent.is_empty() && workspaces.agent(&review_agent).is_none() {
        check_new_alias(&review_agent, "review_agent")?;
        ops.extend(new_agent_ops(
            &review_agent,
            donor.as_ref(),
            Some(&agent_workspace),
        ));
    }
    if !ops.is_empty() && state.zeroclaw.is_none() {
        return Err(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "creating the space's agents needs ZeroClaw",
        ));
    }

    let timeout = Duration::from_secs(config.sync.timeout_secs)
        .clamp(Duration::from_secs(60), MAX_CLONE_TIME);
    let author = Author::agent(&agent);
    let cloned = git_url.is_some();
    let head = if let Some(url) = git_url {
        // Clone before creating ZeroClaw agents so an unreachable URL or auth
        // failure leaves no orphaned agent config behind.
        let clone_dir = dir.clone();
        let init_title = title.clone();
        let clone_author = author.clone();
        let head = blocking(move || {
            osom_spaces::clone_space(
                &clone_dir,
                &url,
                branch.as_deref(),
                &init_title,
                &clone_author,
                timeout,
            )
        })
        .await
        .map_err(clone_failure)?;
        if !ops.is_empty() {
            let zc = state.zeroclaw.as_ref().expect("checked above");
            if let Err((status, msg)) = zc.patch_config(&token, &Value::Array(ops)).await {
                remove_dir(dir).await;
                return Err(fail(
                    status,
                    format!("ZeroClaw refused the new agents: {msg}"),
                ));
            }
        }
        head
    } else {
        if !ops.is_empty() {
            let zc = state.zeroclaw.as_ref().expect("checked above");
            zc.patch_config(&token, &Value::Array(ops))
                .await
                .map_err(|(status, msg)| {
                    fail(status, format!("ZeroClaw refused the new agents: {msg}"))
                })?;
        }
        let init_dir = dir.clone();
        let init_title = title.clone();
        blocking(move || osom_spaces::init_space(&init_dir, &init_title, &author)).await?
    };

    let space = SpaceConfig {
        connections: body.connections,
        telegram_usernames: Default::default(),
        enabled: true,
        agent,
        review_agent,
        path,
        title,
    };
    let added = state
        .config
        .update(|c| {
            if c.spaces.contains_key(&id) {
                return Ok(false);
            }
            c.spaces.insert(id.clone(), space.clone());
            Ok(true)
        })
        .await;
    let failure = match added {
        Ok(true) => None,
        Ok(false) => Some(fail(
            StatusCode::CONFLICT,
            format!("space '{id}' already exists"),
        )),
        Err(e) => Some(fail(StatusCode::INTERNAL_SERVER_ERROR, e)),
    };
    if let Some(failure) = failure {
        if cloned {
            remove_dir(dir).await;
        }
        return Err(failure);
    }
    let info = SpaceInfo {
        imported: cloned,
        ..space_info(&id, &space, Some(head))
    };
    Ok((StatusCode::CREATED, Json(info)).into_response())
}

/// `PATCH /api/spaces/{id}`: change the title or review agent, or archive or
/// restore (`enabled`).
pub async fn handle_update(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSpaceBody>,
) -> ApiResult<Json<SpaceInfo>> {
    if let Some(title) = &body.title
        && title.trim().is_empty()
    {
        return Err(fail(StatusCode::BAD_REQUEST, "title cannot be empty"));
    }
    if let Some(review_agent) = &body.review_agent {
        let trimmed = review_agent.trim();
        if !trimmed.is_empty() {
            validate_agent_alias(trimmed, "review_agent")?;
        }
    }
    let space = state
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
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| not_declared(&id))?;
    Ok(Json(
        space_info_now(&state, &state.config.get(), &id, &space).await,
    ))
}

/// `DELETE /api/spaces/{id}`: archive a space; its repository stays.
pub async fn handle_delete(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let archived = state
        .config
        .update(|c| {
            Ok(c.spaces
                .get_mut(&id)
                .map(|space| space.enabled = false)
                .is_some())
        })
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !archived {
        return Err(not_declared(&id));
    }
    Ok(Json(json!({ "id": id, "archived": true })).into_response())
}

/// `GET /api/spaces/{id}/tree`
pub async fn handle_tree(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    Ok(Json(blocking(move || space.tree()).await?).into_response())
}

/// `GET /api/spaces/{id}/file?path=<rel>&at=<commit>`: raw bytes, with the
/// blob (`ETag`) and the commit they were read at (`X-Commit`; HEAD without
/// `at`). A missing file's 404 carries `X-Commit` too: the commit it is
/// absent at, so a client can send a new file on it.
pub async fn handle_file(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<FileQuery>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    let file = blocking(move || space.read(&q.path, q.at.as_deref())).await?;
    let mut response = Response::new(Body::from(file.bytes));
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(&file.path)),
    );
    if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", file.blob)) {
        h.insert(header::ETAG, v);
    }
    insert_commit(&mut response, &file.commit);
    Ok(response)
}

/// `X-Commit`: the commit a file was read at, or found absent at. A commit
/// id is hex, always a valid header value.
fn insert_commit(response: &mut Response, commit: &str) {
    if let Ok(value) = HeaderValue::from_str(commit) {
        response.headers_mut().insert("x-commit", value);
    }
}

/// The type a space file is served as. Unlike osom-web's own files
/// (`web::mime`), nothing here is HTML, JavaScript or SVG: a file someone
/// put in a space must never run as a page on this origin.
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
    AxumPath(id): AxumPath<String>,
    Query(q): Query<ChangesQuery>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    Ok(Json(blocking(move || space.changes(q.since.as_deref())).await?).into_response())
}

/// `GET /api/spaces/{id}/history?path=<rel>&limit=<n>`
pub async fn handle_history(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    let limit = q.limit.unwrap_or(50);
    Ok(Json(blocking(move || space.history(&q.path, limit)).await?).into_response())
}

/// The bytes of one change: text, base64, or `None` for a delete.
fn change_content(c: &mut ChangeBody) -> Result<Option<Vec<u8>>, SpaceError> {
    if c.delete {
        return Ok(None);
    }
    if let Some(text) = c.content.take() {
        return Ok(Some(text.into_bytes()));
    }
    let Some(b64) = &c.content_b64 else {
        return Err(SpaceError::Invalid(format!(
            "{}: give `content`, `content_b64` or `delete: true`",
            c.path
        )));
    };
    base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .map(Some)
        .map_err(|e| SpaceError::Invalid(format!("{}: content_b64 is not base64: {e}", c.path)))
}

/// `POST /api/spaces/{id}/commits`
pub async fn handle_commit(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CommitBody>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    let mut edits = Vec::with_capacity(body.changes.len());
    for mut c in body.changes {
        let content = change_content(&mut c)?;
        edits.push(Edit {
            path: c.path,
            content,
        });
    }
    let name = body
        .author
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "device".to_string());
    let req = CommitRequest {
        change_id: body.change_id,
        base: body.base,
        author: Author::device(&name),
        message: body
            .message
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| "Edit".to_string()),
        edits,
    };
    let result = blocking(move || space.commit(&req)).await?;
    if !result.conflicts.is_empty() {
        eprintln!(
            "osom-server: space {id}: merged a commit with {} overlapping edit(s)",
            result.conflicts.len()
        );
    }
    Ok(Json(result).into_response())
}

/// `GET /api/spaces/{id}/events`: SSE, one `commit` event per commit that
/// touched the space, with space-relative paths. The first event carries the
/// current head so a client can tell whether it missed anything. The stream
/// ends when the subscriber falls behind and after [`EVENTS_LIFETIME`]; the
/// client reconnects and catches up with `changes`.
pub async fn handle_events(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let space = open_space(&state, &id).await?;
    // Subscribe before reading the head, so nothing falls in between.
    let rx = state.bus.subscribe();
    let head = {
        let space = space.clone();
        blocking(move || space.head()).await?
    };
    let first = json!({ "head": head, "paths": [], "author": "" });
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
        let paths: Vec<&str> = if event.repo == top {
            event
                .paths
                .iter()
                .filter_map(|p| space.relative(p))
                .collect()
        } else {
            Vec::new()
        };
        let out = (!paths.is_empty()).then(|| {
            let data = json!({ "head": event.head, "paths": paths, "author": event.author });
            Ok::<_, Infallible>(SseEvent::default().event("commit").data(data.to_string()))
        });
        std::future::ready(out)
    });
    let stream = hello
        .chain(commits)
        .take_until(tokio::time::sleep(EVENTS_LIFETIME));
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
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
    fn new_agents_follow_zeroclaws_alias_rule() {
        let long = "a".repeat(64);
        assert_eq!(alias_for(&long).len(), 63, "cut to ZeroClaw's limit");
        assert!(is_zeroclaw_alias(&fit_alias(format!(
            "scribe_{}",
            alias_for(&long)
        ))));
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
