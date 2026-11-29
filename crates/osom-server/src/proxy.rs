//! The ZeroClaw gateway behind this server's origin, so osom-web and the
//! desktop app reach the spaces and ZeroClaw at one address with no CORS.
//!
//! Only the client API is forwarded: `/api/*` (minus `/api/spaces`, served
//! here), `/ws/*`, `POST /pair` and `/health`. The dashboard, `/admin/*` and
//! `/pair/code` are not: every forwarded request reaches ZeroClaw from
//! loopback, which some of those routes trust. Requests keep their headers
//! (the client's token included); WebSocket upgrades are bridged byte for
//! byte, and responses stream (SSE included).

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;

use crate::AppState;
use crate::zeroclaw::forwarded_for;

/// Whether a ZeroClaw path (with its leading `/`) is forwarded.
pub fn is_forwarded(method: &Method, path: &str) -> bool {
    let api = path.starts_with("/api/") && !is_spaces(path);
    api || path.starts_with("/ws/")
        || (path == "/pair" && method == Method::POST)
        || path == "/health"
}

fn is_spaces(path: &str) -> bool {
    path == "/api/spaces" || path.starts_with("/api/spaces/")
}

/// `/_zeroclaw/*`: the browser default for the gateway (`osom-web`'s
/// `config.json`), forwarded without its prefix.
pub async fn prefixed(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let rest = req
        .uri()
        .path()
        .strip_prefix("/_zeroclaw")
        .unwrap_or("/")
        .to_string();
    forward_checked(state, peer, req, &rest).await
}

/// `/api/*`, `/ws/*`, `/pair`, `/health` at the root, for clients that use
/// this server's address as the gateway.
pub async fn root(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let path = req.uri().path().to_string();
    forward_checked(state, peer, req, &path).await
}

async fn forward_checked(state: AppState, peer: SocketAddr, req: Request, path: &str) -> Response {
    let path = if path.is_empty() { "/" } else { path };
    if !is_forwarded(req.method(), path) {
        return (StatusCode::NOT_FOUND, "not forwarded to ZeroClaw").into_response();
    }
    let Some(zc) = state.zeroclaw.clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no ZeroClaw configured").into_response();
    };
    let query = req
        .uri()
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let target = format!("{}{path}{query}", zc.base());
    forward(zc.client(), &target, peer, req).await
}

/// Hop-by-hop headers (RFC 9110 §7.6.1), which a proxy doesn't pass on.
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn is_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
        })
        && headers.contains_key(header::UPGRADE)
}

/// Copy `from` without hop-by-hop headers, keeping `Connection`/`Upgrade`
/// for an upgrade.
fn copy_headers(from: &HeaderMap, upgrade: bool) -> HeaderMap {
    let mut out = HeaderMap::with_capacity(from.len());
    for (name, value) in from {
        let hop = HOP_BY_HOP.contains(&name.as_str());
        let keep_for_upgrade = upgrade && (name == header::CONNECTION || name == header::UPGRADE);
        if !hop || keep_for_upgrade {
            out.append(name.clone(), value.clone());
        }
    }
    out
}

/// Send `req` to `target` and stream the answer back.
pub async fn forward(
    client: &crate::zeroclaw::HttpClient,
    target: &str,
    peer: SocketAddr,
    mut req: Request,
) -> Response {
    let upgrade = is_upgrade(req.headers());
    let client_upgrade = upgrade.then(|| hyper::upgrade::on(&mut req));

    let Ok(uri) = target.parse::<Uri>() else {
        return (StatusCode::BAD_GATEWAY, "bad ZeroClaw URL").into_response();
    };
    let mut headers = copy_headers(req.headers(), upgrade);
    if let Some(v) = forwarded_for(req.headers().get("x-forwarded-for"), peer.ip()) {
        headers.insert("x-forwarded-for", v);
    }
    let mut out = hyper::Request::builder()
        .method(req.method().clone())
        .uri(uri)
        .body(req.into_body())
        .expect("a request from valid parts");
    *out.headers_mut() = headers;

    let mut res = match client.request(out).await {
        Ok(res) => res,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                format!("ZeroClaw is not answering: {e}"),
            )
                .into_response();
        }
    };

    if res.status() == StatusCode::SWITCHING_PROTOCOLS {
        let Some(client_upgrade) = client_upgrade else {
            return (StatusCode::BAD_GATEWAY, "unexpected upgrade").into_response();
        };
        let upstream_upgrade = hyper::upgrade::on(&mut res);
        tokio::spawn(async move {
            let (client, upstream) = match tokio::try_join!(client_upgrade, upstream_upgrade) {
                Ok(pair) => pair,
                Err(e) => {
                    eprintln!("osom-server: WebSocket bridge failed: {e}");
                    return;
                }
            };
            let mut client = TokioIo::new(client);
            let mut upstream = TokioIo::new(upstream);
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        });
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        *response.headers_mut() = copy_headers(res.headers(), true);
        return response;
    }

    let status = res.status();
    let headers = copy_headers(res.headers(), false);
    let mut response = Response::new(Body::new(res.into_body()));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    // Let a streamed answer (SSE) through `tailscale serve` unbuffered.
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
    {
        response
            .headers_mut()
            .insert("x-accel-buffering", HeaderValue::from_static("no"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_client_api_is_forwarded() {
        let get = Method::GET;
        assert!(is_forwarded(&get, "/api/sessions"));
        assert!(is_forwarded(&get, "/api/sessions/topic-car/messages"));
        assert!(is_forwarded(&get, "/ws/chat"));
        assert!(is_forwarded(&Method::POST, "/pair"));
        assert!(is_forwarded(&get, "/health"));
        assert!(
            !is_forwarded(&get, "/pair"),
            "GET /pair is not the pairing call"
        );
        assert!(!is_forwarded(&get, "/pair/code"));
        assert!(!is_forwarded(&Method::POST, "/admin/paircode/new"));
        assert!(!is_forwarded(&get, "/"));
        assert!(!is_forwarded(&get, "/_app/index.js"));
        assert!(!is_forwarded(&get, "/api/spaces"), "spaces are served here");
        assert!(!is_forwarded(&get, "/api/spaces/home/tree"));
        assert!(
            is_forwarded(&get, "/api/spacesuit"),
            "only the spaces routes stay"
        );
    }

    #[test]
    fn hop_by_hop_headers_stay_unless_upgrading() {
        let mut h = HeaderMap::new();
        h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
        h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        h.insert(
            "sec-websocket-protocol",
            HeaderValue::from_static("zeroclaw.v1, bearer.t"),
        );
        h.insert(
            header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );
        assert!(is_upgrade(&h));
        let up = copy_headers(&h, true);
        assert!(up.contains_key(header::UPGRADE) && up.contains_key(header::CONNECTION));
        assert!(up.contains_key("sec-websocket-protocol"));
        assert!(!up.contains_key(header::TRANSFER_ENCODING));
        let plain = copy_headers(&h, false);
        assert!(!plain.contains_key(header::UPGRADE) && !plain.contains_key(header::CONNECTION));
    }
}
