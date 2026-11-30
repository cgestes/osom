//! osom-web at `/`: the Dioxus Web bundle, from a folder (`web_dir`) or
//! built into the binary (feature `embed-web`). Paths without an extension
//! get `index.html`, so the app's own routes load. `config.json`, which the
//! app reads for its defaults, is generated from the spaces when the bundle
//! has none.
//!
//! A link to a place in a space, `/go/<space>/<path>`, gets a small page
//! ([`LINK_PAGE`]): in a browser told to, it hands the link to the Mac or
//! iPhone app (`osom://go/<space>/<path>`); otherwise it opens osom-web at
//! `/?go=<space>/<path>`, which opens the same place. The link format is in
//! `crates/osom/src/link.rs`.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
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

/// The page of every link (`/go/…`). Where `localStorage` says `osom.links`
/// is `app` (set by osom-web's "Always on this device"), it opens the link in
/// the app and offers the browser instead; elsewhere it goes on to osom-web.
/// It reads the link from its own address, so the page is the same for all.
pub const LINK_PAGE: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>Osom</title>
<style>
body { margin: 0; padding: 48px 24px; font: 15px/1.5 -apple-system, system-ui, sans-serif; color: #22211f; background: #fcfbf8; }
main { max-width: 28rem; margin: 0 auto; }
a { color: #5b5bd6; }
@media (prefers-color-scheme: dark) {
  body { color: #eae7e0; background: #1b1a18; }
  a { color: #7f7ff2; }
}
</style>
</head>
<body>
<main>
<p id="status">Opening…</p>
<p><a id="browser" href="/">Open links in the browser instead</a></p>
</main>
<script>
const link = location.pathname.slice("/go/".length);
const query = location.search.slice(1);
const web = "/?go=" + link.replace(/&/g, "%26").replace(/\+/g, "%2B") + (query ? "&" + query : "") + location.hash;
const browser = document.getElementById("browser");
browser.href = web;
browser.onclick = () => { try { localStorage.removeItem("osom.links"); } catch (e) {} };
let inApp = false;
try { inApp = localStorage.getItem("osom.links") === "app"; } catch (e) {}
if (inApp) {
    document.getElementById("status").textContent = "Opening Osom…";
    location.href = "osom://go/" + link + location.search + location.hash;
} else {
    location.replace(web);
}
</script>
</body>
</html>
"#;

/// The fallback route: a link's page, a file of the bundle, `config.json`,
/// or `index.html`.
pub async fn serve(State(state): State<AppState>, uri: Uri) -> Response {
    if uri.path().starts_with("/go/") {
        let mut r = Html(LINK_PAGE).into_response();
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return r;
    }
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

/// What the browser app starts on: the gateway on this origin. Space and agent
/// choices are discovered via `/api/spaces` after pairing, never baked into
/// connection settings.
pub fn web_defaults(config: &ServerConfig) -> serde_json::Value {
    json!({
        "zeroclaw": "/_zeroclaw",
        "name": crate::tailnet::server_name(config),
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
    fn web_defaults_advertises_only_the_gateway_and_server_name() {
        let mut config = ServerConfig {
            name: Some("studio-mac".into()),
            ..Default::default()
        };
        config.spaces.insert(
            "personal".into(),
            crate::config::SpaceConfig {
                agent: "luc".into(),
                review_agent: "scribe-personal".into(),
                ..Default::default()
            },
        );
        let d = web_defaults(&config);
        assert_eq!(d["zeroclaw"], "/_zeroclaw");
        assert_eq!(d["name"], "studio-mac");
        assert!(d.get("space").is_none());
        assert!(d.get("agent").is_none());
        assert!(d.get("comment_agent").is_none());
    }
}
