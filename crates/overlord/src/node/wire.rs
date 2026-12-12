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
    let (mut sink, stream) = socket.split();
    tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    tokio::spawn(read_into(stream, tx, |message| match message {
        Message::Text(text) => Read::Text(text.to_string()),
        Message::Close(_) => Read::Close,
        Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => Read::Other,
    }));
    mine
}

/// What one message of a socket is to its wire.
enum Read {
    Text(String),
    Close,
    Other,
}

/// Hand each text message of `stream` on `tx` until the stream ends or closes, or until whoever holds the wire drops
/// it (`tx` closed): the stream is dropped then, so a socket whose peer never closes (one refused in its challenge, a
/// client that never answered) does not linger.
async fn read_into<S, M, E>(mut stream: S, tx: UnboundedSender<String>, read: fn(M) -> Read)
where
    S: futures_util::Stream<Item = Result<M, E>> + Unpin,
{
    loop {
        tokio::select! {
            () = tx.closed() => break,
            message = stream.next() => match message {
                Some(Ok(message)) => match read(message) {
                    Read::Text(text) => {
                        if tx.send(text).is_err() {
                            break;
                        }
                    }
                    Read::Other => {}
                    Read::Close => break,
                },
                Some(Err(_)) | None => break,
            },
        }
    }
}

/// The node's connection to the central's uplink at `url` (`ws://` or `wss://`, `/node/v1/uplink`).
pub async fn dial(url: &str) -> Result<Wire, Error> {
    let (socket, _) = tokio_tungstenite::connect_async(url)
        .await
        .map_err(|e| Error::Unavailable(format!("uplink {url}: {e}")))?;
    let (mine, theirs) = Wire::pair();
    let Wire { tx, mut rx } = theirs;
    let (mut sink, stream) = socket.split();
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
    tokio::spawn(read_into(stream, tx, |message| match message {
        tungstenite::Message::Text(text) => Read::Text(text.to_string()),
        tungstenite::Message::Close(_) => Read::Close,
        _ => Read::Other,
    }));
    Ok(mine)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::sync::mpsc::unbounded_channel;

    use super::{Read, read_into};

    /// A socket's read half, as a stream of messages the test sends.
    fn socket() -> (
        tokio::sync::mpsc::UnboundedSender<Result<&'static str, ()>>,
        impl futures_util::Stream<Item = Result<&'static str, ()>> + Unpin,
    ) {
        let (tx, mut rx) = unbounded_channel();
        (
            tx,
            futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx)),
        )
    }

    fn read(message: &'static str) -> Read {
        match message {
            "close" => Read::Close,
            "ping" => Read::Other,
            text => Read::Text(text.to_owned()),
        }
    }

    #[tokio::test]
    async fn the_reader_hands_text_on_and_ends_with_the_wire_or_a_close() {
        let (peer, stream) = socket();
        let (tx, mut rx) = unbounded_channel();
        let reader = tokio::spawn(read_into(stream, tx, read));
        peer.send(Ok("ping")).unwrap();
        peer.send(Ok("hello")).unwrap();
        assert_eq!(rx.recv().await.as_deref(), Some("hello"));
        // Whoever held the wire dropped it: the reader ends and drops the socket's read half, though the peer is
        // silent and never closes.
        drop(rx);
        reader.await.unwrap();
        assert!(peer.is_closed(), "the socket's read half is gone");

        let (peer, stream) = socket();
        let (tx, mut rx) = unbounded_channel();
        let reader = tokio::spawn(read_into(stream, tx, read));
        peer.send(Ok("close")).unwrap();
        reader.await.unwrap();
        assert_eq!(rx.recv().await, None, "a close ends the wire");
        let (peer, stream) = socket();
        let (tx, mut rx) = unbounded_channel();
        let reader = tokio::spawn(read_into(stream, tx, read));
        peer.send(Err(())).unwrap();
        reader.await.unwrap();
        assert_eq!(rx.recv().await, None, "a failure ends the wire");
    }
}
