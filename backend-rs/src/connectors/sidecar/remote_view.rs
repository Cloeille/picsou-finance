//! The WebSocket relay between a member's browser and the sidecar's remote-browser display
//! (`/remote/view/{processId}`): binary frames both ways, one side ending closes the other.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt, StreamExt};
use http::{HeaderMap, HeaderName, HeaderValue, header};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame as UpstreamCloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::connectors::sidecar::client::API_KEY_HEADER;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::RequestOrigin;

/// The VNC bytes travel as binary frames; noVNC asks for this subprotocol.
pub const SUBPROTOCOL: &str = "binary";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The size of the client's screen, for the sidecar's virtual display (the sidecar clamps it).
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

pub type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The largest message accepted from the member's browser: noVNC sends key, pointer and small
/// clipboard messages; nothing legitimate comes close to this.
pub const MAX_CLIENT_MESSAGE_BYTES: usize = 256 * 1024;

/// A browser WebSocket handshake carries cookies and is not covered by CORS: when it names an
/// Origin, that must be this server's own (scheme, host and port, explicit default ports and
/// IPv6 hosts included, as the CORS filter compares them). A client without one (not a browser)
/// is let through.
pub fn same_origin(origin: &RequestOrigin, headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::ORIGIN) else {
        return true;
    };
    value
        .to_str()
        .is_ok_and(|o| crate::http::is_same_origin(origin, o))
}

/// `http(s)://host` as `ws(s)://host`, whatever the case of the scheme.
pub fn websocket_url(base: &str) -> String {
    match base.get(..4) {
        Some(scheme) if scheme.eq_ignore_ascii_case("http") => {
            // "s" of https keeps its case out of the way: ws:// or wss:// only.
            let rest = &base[4..];
            match rest.strip_prefix(['s', 'S']) {
                Some(after) => format!("wss{after}"),
                None => format!("ws{rest}"),
            }
        }
        _ => base.to_owned(),
    }
}

/// Opens the sidecar's end, presenting the shared key and the `binary` subprotocol.
pub async fn connect(url: &str, key: Option<&str>) -> AppResult<Upstream> {
    let unavailable = || {
        AppError::status(
            http::StatusCode::BAD_GATEWAY,
            "The remote browser is unavailable",
        )
    };
    let mut request = url.into_client_request().map_err(|_| unavailable())?;
    let headers = request.headers_mut();
    headers.insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(SUBPROTOCOL),
    );
    if let Some(key) = key {
        let value = HeaderValue::from_str(key).map_err(|_| unavailable())?;
        let name = HeaderName::from_bytes(API_KEY_HEADER.as_bytes()).map_err(|_| unavailable())?;
        headers.insert(name, value);
    }
    let (stream, _) =
        tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
    Ok(stream)
}

/// Pumps frames until either side ends, then closes the other.
pub async fn relay(client: WebSocket, upstream: Upstream) {
    let (mut client_tx, mut client_rx) = client.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();

    let to_upstream = async {
        while let Some(Ok(message)) = client_rx.next().await {
            let forwarded = match message {
                Message::Binary(bytes) => UpstreamMessage::Binary(bytes),
                Message::Text(text) => UpstreamMessage::Text(text.as_str().into()),
                Message::Ping(bytes) => UpstreamMessage::Ping(bytes),
                Message::Pong(bytes) => UpstreamMessage::Pong(bytes),
                Message::Close(_) => break,
            };
            if upstream_tx.send(forwarded).await.is_err() {
                break;
            }
        }
        let _ = upstream_tx
            .send(UpstreamMessage::Close(Some(UpstreamCloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            })))
            .await;
    };
    let to_client = async {
        while let Some(Ok(message)) = upstream_rx.next().await {
            let forwarded = match message {
                UpstreamMessage::Binary(bytes) => Message::Binary(bytes),
                UpstreamMessage::Text(text) => Message::Text(text.as_str().into()),
                UpstreamMessage::Ping(bytes) => Message::Ping(bytes),
                UpstreamMessage::Pong(bytes) => Message::Pong(bytes),
                UpstreamMessage::Close(_) => break,
                UpstreamMessage::Frame(_) => continue,
            };
            if client_tx.send(forwarded).await.is_err() {
                break;
            }
        }
        let _ = client_tx
            .send(Message::Close(Some(CloseFrame {
                code: 1000,
                reason: "".into(),
            })))
            .await;
    };
    tokio::select! {
        () = to_upstream => {}
        () = to_client => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(scheme: &'static str, host: &str, port: u16) -> RequestOrigin {
        RequestOrigin {
            scheme,
            host: host.to_owned(),
            port,
        }
    }

    fn headers(origin: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert(
            header::ORIGIN,
            HeaderValue::from_str(origin).expect("origin"),
        );
        map
    }

    #[test]
    fn an_origin_with_the_explicit_default_port_is_this_server() {
        let own = origin("https", "picsou.example", 443);
        assert!(same_origin(&own, &headers("https://picsou.example:443")));
        assert!(same_origin(&own, &headers("https://picsou.example")));
        assert!(same_origin(&own, &headers("HTTPS://Picsou.Example/")));
    }

    #[test]
    fn ipv6_hosts_and_other_ports_are_compared_as_origins() {
        let own = origin("http", "[::1]", 8080);
        assert!(same_origin(&own, &headers("http://[::1]:8080")));
        assert!(!same_origin(&own, &headers("http://[::1]:9090")));
        assert!(!same_origin(&own, &headers("https://[::1]:8080")));
    }

    #[test]
    fn a_foreign_or_unparseable_origin_is_refused_and_no_origin_is_let_through() {
        let own = origin("https", "picsou.example", 443);
        assert!(!same_origin(&own, &headers("https://evil.example")));
        assert!(!same_origin(&own, &headers("null")));
        assert!(same_origin(&own, &HeaderMap::new()));
    }

    #[test]
    fn an_upgrade_forwarded_as_wss_by_traefik_is_this_server() {
        let mut request = HeaderMap::new();
        request.insert(header::HOST, HeaderValue::from_static("picsou.example"));
        request.insert("x-forwarded-proto", HeaderValue::from_static("wss"));
        let own = crate::http::client_ip::resolve_origin(&request);
        assert!(same_origin(&own, &headers("https://picsou.example")));
        assert!(!same_origin(&own, &headers("https://evil.example")));
    }

    #[test]
    fn the_websocket_url_replaces_the_scheme_in_any_case() {
        assert_eq!(
            websocket_url("http://amex-auth:8001"),
            "ws://amex-auth:8001"
        );
        assert_eq!(websocket_url("https://amex.example"), "wss://amex.example");
        assert_eq!(
            websocket_url("HTTP://amex-auth:8001"),
            "ws://amex-auth:8001"
        );
        assert_eq!(websocket_url("HTTPS://amex.example"), "wss://amex.example");
        assert_eq!(
            websocket_url("http://httpbin-http:8001"),
            "ws://httpbin-http:8001"
        );
    }
}
