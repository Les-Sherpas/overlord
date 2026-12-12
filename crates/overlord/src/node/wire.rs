//! One uplink connection's text messages, as either side reads and writes them: a [`Wire`] is a channel pair, so the
//! uplink's logic never sees a socket. The central's side is an axum WebSocket ([`axum_wire`]), the node's a
//! tokio-tungstenite client ([`dial`]); a test joins two ends in memory ([`Wire::pair`]).
//!
//! A peer closing the connection, or its socket failing, is the [`Wire::rx`] ending; dropping a [`Wire`] closes it.

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt as _, StreamExt as _};
use overlord_core::Error;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite;

/// One connection: what this side sends, and what the peer sent.
#[derive(Debug)]
pub struct Wire {
    pub tx: UnboundedSender<String>,
    pub rx: UnboundedReceiver<String>,
}

impl Wire {
    /// Two ends of one in-memory connection: what one sends the other receives.
    pub fn pair() -> (Wire, Wire) {
        let (a_tx, b_rx) = unbounded_channel();
        let (b_tx, a_rx) = unbounded_channel();
        (Wire { tx: a_tx, rx: a_rx }, Wire { tx: b_tx, rx: b_rx })
    }

    /// Send one message; false once the connection is gone.
    pub fn send(&self, text: String) -> bool {
        self.tx.send(text).is_ok()
    }
}

/// The central's end of a node's WebSocket: text messages both ways; a binary message is dropped, a close or a
/// failure ends the wire.
pub fn axum_wire(socket: WebSocket) -> Wire {
    let (mine, theirs) = Wire::pair();
    let Wire { tx, mut rx } = theirs;
    let (mut sink, mut stream) = socket.split();
    tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                Message::Text(text) => {
                    if tx.send(text.to_string()).is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => {}
            }
        }
    });
    mine
}

/// The node's connection to the central's uplink at `url` (`ws://` or `wss://`, `/node/v1/uplink`).
pub async fn dial(url: &str) -> Result<Wire, Error> {
    let (socket, _) = tokio_tungstenite::connect_async(url)
        .await
        .map_err(|e| Error::Unavailable(format!("uplink {url}: {e}")))?;
    let (mine, theirs) = Wire::pair();
    let Wire { tx, mut rx } = theirs;
    let (mut sink, mut stream) = socket.split();
    tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink
                .send(tungstenite::Message::Text(text.into()))
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = sink.close().await;
    });
    tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                tungstenite::Message::Text(text) => {
                    if tx.send(text.to_string()).is_err() {
                        break;
                    }
                }
                tungstenite::Message::Close(_) => break,
                _ => {}
            }
        }
    });
    Ok(mine)
}
