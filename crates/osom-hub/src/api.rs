//! `/api/spaces/{id}` on the gateway, and the JSON it speaks
//! (`docs/spaces-protocol.md`). One async client for both the Mac's
//! background sync and the browser's live space.
use crate::{Result, encode, resolve_url, ws};
use serde::{Deserialize, Serialize};

/// A file's new blob since some commit; `None` when it was deleted.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub blob: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Changes {
    pub head: String,
    /// `since` was unknown: `changes` lists every file.
    #[serde(default)]
    pub full: bool,
    pub changes: Vec<Change>,
}

/// A file the server merged with overlapping edits, keeping both sides.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Conflict {
    pub path: String,
}

/// The server's answer to a commit.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Committed {
    /// The commit holding the edit exactly as sent.
    pub commit: String,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

/// One edit to one file, as sent to the server.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEdit {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_b64: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delete: bool,
}

/// Why a commit failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    /// Try again later: offline, server busy, not paired yet.
    Retry(String),
    /// The server will never accept this edit as it is.
    Refused(String),
}

/// A file as `GET /file` answers: its bytes (`None` when it doesn't exist)
/// and the commit they were read at, or it was absent at (`X-Commit`).
pub struct FileRead {
    pub bytes: Option<Vec<u8>>,
    pub commit: Option<String>,
}

/// Every file at the head (`GET /tree`).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Clone, Debug, Deserialize)]
pub struct Tree {
    pub head: String,
    pub files: Vec<TreeFile>,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Clone, Debug, Deserialize)]
pub struct TreeFile {
    pub path: String,
    #[serde(default)]
    pub size: u64,
    /// The file's git blob: it changes whenever the content does.
    #[serde(default)]
    pub blob: Option<String>,
}

/// `/api/spaces/{id}` on the gateway.
pub struct SpaceApi {
    base: String,
    id: String,
    token: Option<String>,
    http: reqwest::Client,
}

/// A call that got no answer: why, and a sign of it (`reach`).
fn no_answer(e: reqwest::Error) -> String {
    crate::reach::sign(crate::reach::Sign::NoAnswer, e.url().map_or("", |u| u.as_str()));
    e.to_string()
}

fn client() -> reqwest::Client {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // No limit on a whole call: a large file takes as long as it needs,
        // as long as bytes keep moving.
        reqwest::Client::builder()
            .user_agent("osom")
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(30))
            .pool_max_idle_per_host(8)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        reqwest::Client::new()
    }
}

impl SpaceApi {
    pub fn new(base: &str, id: &str, token: Option<String>) -> Self {
        Self {
            base: base.trim_end_matches('/').into(),
            id: id.into(),
            token,
            http: client(),
        }
    }

    pub(crate) fn url(&self, rest: &str) -> String {
        resolve_url(&format!("{}/api/spaces/{}{rest}", self.base, encode(&self.id)))
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn token(&self) -> Option<String> {
        self.token.clone()
    }

    fn bearer(&self) -> Result<String> {
        let device = if cfg!(target_arch = "wasm32") { "browser" } else { "Mac" };
        self.token
            .as_deref()
            .map(|t| format!("Bearer {t}"))
            .ok_or_else(|| format!("This {device} is not paired with ZeroClaw yet"))
    }

    /// What changed since commit `since` (every file when `None` or unknown).
    pub async fn get_changes(&self, since: Option<&str>) -> Result<Changes> {
        let query = since.map(|s| format!("?since={}", encode(s))).unwrap_or_default();
        let (http, url, bearer) = (self.http.clone(), self.url(&format!("/changes{query}")), self.bearer()?);
        ws::io(async move {
            let resp = http.get(&url).header("Authorization", bearer).send().await.map_err(no_answer)?;
            let status = resp.status().as_u16();
            let body = resp.text().await.map_err(|e| e.to_string())?;
            if !(200..300).contains(&status) {
                return Err(format!("HTTP {status}: {}", body.trim()));
            }
            serde_json::from_str(&body).map_err(|e| format!("space changes: {e}"))
        })
        .await
    }

    /// A file at commit `at` (the head when `None`), with the commit it was
    /// read at, or absent at.
    pub async fn get_file(&self, path: &str, at: Option<&str>) -> Result<FileRead> {
        let at = at.map(|c| format!("&at={}", encode(c))).unwrap_or_default();
        // `missing=ok`: a missing file is a 204, which a browser doesn't log
        // as an error; an older server still answers 404.
        let url = self.url(&format!("/file?path={}{at}&missing=ok", encode(path)));
        let (http, bearer) = (self.http.clone(), self.bearer()?);
        ws::io(async move {
            let resp = http.get(&url).header("Authorization", bearer).send().await.map_err(no_answer)?;
            let status = resp.status().as_u16();
            let commit = resp.headers().get("x-commit").and_then(|v| v.to_str().ok()).map(str::to_string);
            // Only a 204 or a 404 naming its commit means "no such file": any
            // other (an undeclared space, an older server) is an error, never
            // an empty page.
            if matches!(status, 204 | 404) && commit.is_some() {
                return Ok(FileRead { bytes: None, commit });
            }
            let bytes = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
            if status == 204 || !(200..300).contains(&status) {
                return Err(format!("HTTP {status}: {}", String::from_utf8_lossy(&bytes).trim()));
            }
            Ok(FileRead { bytes: Some(bytes), commit })
        })
        .await
    }

    /// Send a commit (`POST /commits`).
    pub async fn post_commit(&self, body: serde_json::Value) -> std::result::Result<Committed, SendError> {
        let bearer = self.bearer().map_err(SendError::Retry)?;
        let (http, url) = (self.http.clone(), self.url("/commits"));
        ws::io(async move {
            let resp = http
                .post(&url)
                .header("Authorization", bearer)
                .header("Content-Type", "application/json")
                .body(body.to_string())
                .send()
                .await
                .map_err(|e| SendError::Retry(no_answer(e)))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.map_err(|e| SendError::Retry(e.to_string()))?;
            match status {
                200..=299 => serde_json::from_str(&text).map_err(|e| SendError::Retry(format!("commit answer: {e}"))),
                400 | 413 | 422 => Err(SendError::Refused(format!("HTTP {status}: {}", text.trim()))),
                _ => Err(SendError::Retry(format!("HTTP {status}: {}", text.trim()))),
            }
        })
        .await
    }

    /// Every file at the head.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub async fn get_tree(&self) -> Result<Tree> {
        let (http, url, bearer) = (self.http.clone(), self.url("/tree"), self.bearer()?);
        ws::io(async move {
            let resp = http.get(&url).header("Authorization", bearer).send().await.map_err(no_answer)?;
            let status = resp.status().as_u16();
            let body = resp.text().await.map_err(|e| e.to_string())?;
            if !(200..300).contains(&status) {
                return Err(format!("HTTP {status}: {}", body.trim()));
            }
            serde_json::from_str(&body).map_err(|e| format!("space tree: {e}"))
        })
        .await
    }
}

/// The Mac's background sync calls the server from its own thread.
#[cfg(not(target_arch = "wasm32"))]
impl crate::spaces::Remote for SpaceApi {
    fn changes(&self, since: Option<&str>) -> Result<Changes> {
        ws::block_on(self.get_changes(since))
    }

    fn file(&self, path: &str, at: &str) -> Result<Vec<u8>> {
        ws::block_on(self.get_file(path, Some(at)))?
            .bytes
            .ok_or_else(|| format!("{path}: not in commit {at}"))
    }

    fn commit(&self, entry: &crate::spaces::Outgoing) -> std::result::Result<Committed, SendError> {
        ws::block_on(self.post_commit(entry.wire()))
    }
}
