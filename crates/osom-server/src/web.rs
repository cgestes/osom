//! osom-web at `/`: the Dioxus Web bundle, from a folder (`web_dir`) or
//! built into the binary (feature `embed-web`). Paths without an extension
//! get `index.html`, so the app's own routes load. `config.json`, which the
//! app reads for its defaults, is generated from the spaces when the bundle
//! has none.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::AppState;
use crate::config::{ServerConfig, is_safe_relative};

#[cfg(feature = "embed-web")]
static EMBEDDED: include_dir::Dir<'_> = include_dir::include_dir!("$OSOM_WEB_DIST");

/// Where the bundle comes from.
#[derive(Clone, Debug)]
pub enum WebSource {
    Dir(PathBuf),
    #[cfg(feature = "embed-web")]
    Embedded,
    None,
}

impl WebSource {
    /// `web_dir` when set, else the built-in bundle when there is one.
    pub fn pick(web_dir: Option<PathBuf>) -> Self {
        match web_dir {
            Some(dir) => Self::Dir(dir),
            #[cfg(feature = "embed-web")]
            None => Self::Embedded,
            #[cfg(not(feature = "embed-web"))]
            None => Self::None,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Dir(dir) => dir.display().to_string(),
            #[cfg(feature = "embed-web")]
            Self::Embedded => "built in".into(),
            Self::None => "none (set web_dir, or build with --features embed-web)".into(),
        }
    }

    async fn read(&self, rel: &str) -> Option<Cow<'static, [u8]>> {
        match self {
            Self::Dir(dir) => {
                let path = dir.join(rel);
                // Only regular files inside the folder.
                let meta = tokio::fs::metadata(&path).await.ok()?;
                if !meta.is_file() {
                    return None;
                }
                tokio::fs::read(&path).await.ok().map(Cow::Owned)
            }
            #[cfg(feature = "embed-web")]
            Self::Embedded => EMBEDDED.get_file(rel).map(|f| Cow::Borrowed(f.contents())),
            Self::None => None,
        }
    }
}

/// The fallback route: a file of the bundle, `config.json`, or `index.html`.
pub async fn serve(State(state): State<AppState>, uri: Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    let rel = if raw.is_empty() { "index.html" } else { raw };
    let Ok(rel) = percent_encoding::percent_decode_str(rel).decode_utf8() else {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    };
    if !is_safe_relative(&rel) {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    }
    if let Some(bytes) = state.web.read(&rel).await {
        return file(&rel, bytes);
    }
    if rel == "config.json" {
        let mut r = axum::Json(web_defaults(&state.config.get())).into_response();
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return r;
    }
    let has_extension = Path::new(rel.as_ref())
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.contains('.'));
    if !has_extension && let Some(bytes) = state.web.read("index.html").await {
        return file("index.html", bytes);
    }
    if matches!(*state.web, WebSource::None) {
        return (
            StatusCode::NOT_FOUND,
            "osom-web is not installed here: set `web_dir` in server.toml",
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}

/// What the browser app starts on: the gateway on this origin and the first
/// space.
pub fn web_defaults(config: &ServerConfig) -> serde_json::Value {
    let first = config.spaces.iter().find(|(_, s)| s.enabled);
    let (space, agent, comment_agent) = match first {
        Some((id, s)) => (
            id.as_str(),
            s.agent.as_str(),
            if s.review_agent.is_empty() {
                "scribe"
            } else {
                s.review_agent.as_str()
            },
        ),
        None => ("home", "home", "scribe"),
    };
    json!({
        "space": space,
        "zeroclaw": "/_zeroclaw",
        "agent": agent,
        "comment_agent": comment_agent,
    })
}

fn file(rel: &str, bytes: Cow<'static, [u8]>) -> Response {
    let mut r = Response::new(axum::body::Body::from(bytes));
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime(rel)));
    // dx names the bundle's assets after their content (`-dxh<hash>`), so a
    // browser keeps them; the pages that name them are always checked.
    let cache = if rel.contains("-dxh") {
        Some("public, max-age=31536000, immutable")
    } else if rel == "index.html" || rel == "config.json" {
        Some("no-cache")
    } else {
        None
    };
    if let Some(cache) = cache {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    r
}

fn mime(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_assets_are_kept_and_pages_rechecked() {
        let cache = |rel: &str| {
            file(rel, Cow::Borrowed(b""))
                .headers()
                .get(header::CACHE_CONTROL)
                .map(|v| v.to_str().expect("ascii").to_string())
        };
        assert_eq!(
            cache("assets/osom-web_bg-dxh4e95e6e28af50a8.wasm").as_deref(),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(cache("index.html").as_deref(), Some("no-cache"));
        assert_eq!(cache("icon.svg"), None);
    }

    #[test]
    fn the_app_starts_on_the_first_enabled_space() {
        let mut config = ServerConfig::default();
        assert_eq!(web_defaults(&config)["space"], "home");
        config.spaces.insert(
            "family".into(),
            crate::config::SpaceConfig {
                enabled: false,
                agent: "fam".into(),
                ..Default::default()
            },
        );
        config.spaces.insert(
            "personal".into(),
            crate::config::SpaceConfig {
                agent: "luc".into(),
                review_agent: "scribe-personal".into(),
                ..Default::default()
            },
        );
        let d = web_defaults(&config);
        assert_eq!(d["space"], "personal");
        assert_eq!(d["agent"], "luc");
        assert_eq!(d["comment_agent"], "scribe-personal");
        assert_eq!(d["zeroclaw"], "/_zeroclaw");
    }
}
