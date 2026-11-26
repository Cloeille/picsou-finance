//! The WebSocket relay between a member's browser and the sidecar's remote-browser display
//! (`/remote/view/{processId}`): binary frames both ways, one side ending closes the other.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt, StreamExt};
use http::{HeaderMap, HeaderName, HeaderValue, header};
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

pub type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A browser WebSocket handshake carries cookies and is not covered by CORS: when it names an
/// Origin, that must be this server's own. A client without one (not a browser) is let through.
pub fn same_origin(origin: &RequestOrigin, headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::ORIGIN) else {
        return true;
    };
    value.to_str().is_ok_and(|o| {
        o.trim_end_matches('/')
            .eq_ignore_ascii_case(&origin.base_url())
    })
}

/// Opens the sidecar's end, presenting the shared key and the `binary` subprotocol.
pub async fn connect(url: &str, key: Option<&str>) -> AppResult<Upstream> {
    let unavailable = || {
        AppError::status(
            http::StatusCode::BAD_GATEWAY,
            "The American Express remote browser is unavailable",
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
