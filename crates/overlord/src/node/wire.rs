//! One uplink connection's text messages, as either side reads and writes them: a [`Wire`] is a channel pair, so the
//! uplink's logic never sees a socket. The central's side is an axum WebSocket ([`axum_wire`]), the node's a
//! tokio-tungstenite client ([`dial`]); a test joins two ends in memory ([`Wire::pair`]).
//!
//! A peer closing the connection, or its socket failing, is the [`Wire::rx`] ending; dropping a [`Wire`] closes it.
//! The node's end also pings the central every [`PING_EVERY`] and ends its wire when the central says nothing (no
//! pong, no frame) within [`SILENT_WITHIN`]: a link whose peer is gone without a close (a sleeping laptop, a dropped
//! route) is seen, and the uplink reconnects.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use futures_util::{Sink, SinkExt as _, StreamExt as _};
use overlord_core::{Clock, Error};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite;

/// How often the node pings the central on its uplink.
pub const PING_EVERY: Duration = Duration::from_secs(15);
/// How long the node's uplink may hear nothing from the central before it drops the connection: a ping's interval
/// and 15 s for its pong.
pub const SILENT_WITHIN: Duration = Duration::from_secs(30);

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
    tokio::spawn(read_into(stream, tx, read_axum, None));
    mine
}

fn read_axum(message: Message) -> Read {
    match message {
        Message::Text(text) => Read::Text(text.to_string()),
        Message::Close(_) => Read::Close,
        Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => Read::Other,
    }
}

/// What one message of a socket is to its wire.
enum Read {
    Text(String),
    Close,
    Other,
}

/// Why a reader stopped.
#[derive(Debug, PartialEq, Eq)]
enum ReadEnd {
    /// Whoever held the wire dropped it.
    Dropped,
    /// The peer closed, or the socket failed.
    Closed,
    /// The peer said nothing within its deadline.
    Silent,
}

/// How long a reader waits for the peer's next message, on which clock: none for the central's end.
type Silence = Option<(Arc<dyn Clock>, Duration)>;

fn silence_deadline(silence: &Silence) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
    match silence {
        Some((clock, within)) => clock.sleep(*within),
        None => Box::pin(std::future::pending()),
    }
}

/// Hand each text message of `stream` on `tx` until the stream ends or closes, until whoever holds the wire drops it
/// (`tx` closed), or until the peer sends nothing at all (a text, a ping, a pong) within `silence`: the stream is
/// dropped then, so a socket whose peer never closes (one refused in its challenge, a client that never answered, a
/// peer gone without a close) does not linger.
async fn read_into<S, M, E>(
    mut stream: S,
    tx: UnboundedSender<String>,
    read: fn(M) -> Read,
    silence: Silence,
) -> ReadEnd
where
    S: futures_util::Stream<Item = Result<M, E>> + Unpin,
{
    let mut deadline = silence_deadline(&silence);
    loop {
        tokio::select! {
            () = tx.closed() => return ReadEnd::Dropped,
            () = &mut deadline => return ReadEnd::Silent,
            message = stream.next() => match message {
                Some(Ok(message)) => {
                    deadline = silence_deadline(&silence);
                    match read(message) {
                        Read::Text(text) => {
                            if tx.send(text).is_err() {
                                return ReadEnd::Dropped;
                            }
                        }
                        Read::Other => {}
                        Read::Close => return ReadEnd::Closed,
                    }
                }
                Some(Err(_)) | None => return ReadEnd::Closed,
            },
        }
    }
}

/// The node's connection to the central's uplink at `url` (`ws://` or `wss://`, `/node/v1/uplink`), kept alive on
/// `clock` ([`node_wire`]).
pub async fn dial(url: &str, clock: Arc<dyn Clock>) -> Result<Wire, Error> {
    let (socket, _) = tokio_tungstenite::connect_async(url)
        .await
        .map_err(|e| Error::Unavailable(format!("uplink {url}: {e}")))?;
    let (sink, stream) = socket.split();
    Ok(node_wire(sink, stream, clock))
}

/// The node's wire over a WebSocket's two halves: text both ways, a ping every [`PING_EVERY`], and the wire ended
/// when the central says nothing within [`SILENT_WITHIN`]; the writer is stopped then, though it may be stuck on a
/// socket that takes no more bytes. The central's pongs come from its WebSocket server, which answers every ping.
pub fn node_wire<K, S, E>(sink: K, stream: S, clock: Arc<dyn Clock>) -> Wire
where
    K: Sink<tungstenite::Message> + Unpin + Send + 'static,
    S: futures_util::Stream<Item = Result<tungstenite::Message, E>> + Unpin + Send + 'static,
    E: Send + 'static,
{
    let (mine, theirs) = Wire::pair();
    let Wire { tx, rx } = theirs;
    let writer = tokio::spawn(write_pinging(sink, rx, Arc::clone(&clock)));
    tokio::spawn(async move {
        let ended = read_into(stream, tx, read_tungstenite, Some((clock, SILENT_WITHIN))).await;
        if ended == ReadEnd::Silent {
            tracing::warn!(
                "node uplink: the central said nothing within {} s, not even a pong: the connection is dropped",
                SILENT_WITHIN.as_secs()
            );
            writer.abort();
        }
    });
    mine
}

fn read_tungstenite(message: tungstenite::Message) -> Read {
    match message {
        tungstenite::Message::Text(text) => Read::Text(text.to_string()),
        tungstenite::Message::Close(_) => Read::Close,
        _ => Read::Other,
    }
}

/// Send each text of `rx` on `sink`, and a ping every [`PING_EVERY`], until `rx` ends or the socket fails.
async fn write_pinging<K>(mut sink: K, mut rx: UnboundedReceiver<String>, clock: Arc<dyn Clock>)
where
    K: Sink<tungstenite::Message> + Unpin,
{
    let mut ping = clock.sleep(PING_EVERY);
    loop {
        let message = tokio::select! {
            text = rx.recv() => match text {
                Some(text) => tungstenite::Message::Text(text.into()),
                None => break,
            },
            () = &mut ping => {
                ping = clock.sleep(PING_EVERY);
                tungstenite::Message::Ping(tungstenite::Bytes::default())
            }
        };
        if sink.send(message).await.is_err() {
            break;
        }
    }
    let _ = sink.close().await;
}

/// A node's wire over an in-memory WebSocket, for tests: the node's end, the central's end (its text messages), and a
/// message for each ping the node sent. `pong`: the central's server answers each ping, as a WebSocket server does.
#[cfg(test)]
pub fn fake_node_socket(clock: Arc<dyn Clock>, pong: bool) -> (Wire, Wire, UnboundedReceiver<()>) {
    let (to_node, mut node_reads) = unbounded_channel::<tungstenite::Message>();
    let stream = futures_util::stream::poll_fn(move |cx| {
        node_reads.poll_recv(cx).map(|m| m.map(Ok::<_, ()>))
    });
    let (central_tx, mut central_sends) = unbounded_channel::<String>();
    let bridge = to_node.clone();
    tokio::spawn(async move {
        while let Some(text) = central_sends.recv().await {
            let _ = bridge.send(tungstenite::Message::Text(text.into()));
        }
    });
    let (texts, central_rx) = unbounded_channel::<String>();
    let (pinged, pings) = unbounded_channel::<()>();
    let sink = Box::pin(futures_util::sink::unfold(
        (texts, pinged, to_node),
        move |(texts, pinged, back), message: tungstenite::Message| async move {
            match message {
                tungstenite::Message::Text(text) => {
                    let _ = texts.send(text.to_string());
                }
                tungstenite::Message::Ping(payload) => {
                    let _ = pinged.send(());
                    if pong {
                        let _ = back.send(tungstenite::Message::Pong(payload));
                    }
                }
                _ => {}
            }
            Ok::<_, std::convert::Infallible>((texts, pinged, back))
        },
    ));
    let node = node_wire(sink, stream, clock);
    let central = Wire {
        tx: central_tx,
        rx: central_rx,
    };
    (node, central, pings)
}

/// `wire`, every message both ways kept in `into` as it passes, for tests: what is sent on the returned wire goes on
/// `wire`, what `wire` receives reaches the returned wire.
#[cfg(test)]
pub fn recorded(wire: Wire, into: Arc<std::sync::Mutex<Vec<String>>>) -> Wire {
    let keep = |into: &std::sync::Mutex<Vec<String>>, text: &str| {
        into.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(text.to_owned());
    };
    let (mine, theirs) = Wire::pair();
    let Wire {
        tx: up,
        rx: mut down,
    } = theirs;
    let Wire {
        tx: out,
        rx: mut inbound,
    } = wire;
    let outgoing = Arc::clone(&into);
    tokio::spawn(async move {
        while let Some(text) = down.recv().await {
            keep(&outgoing, &text);
            if out.send(text).is_err() {
                return;
            }
        }
    });
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = up.closed() => return,
                text = inbound.recv() => {
                    let Some(text) = text else { return };
                    keep(&into, &text);
                    if up.send(text).is_err() {
                        return;
                    }
                }
            }
        }
    });
    mine
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use overlord_core::clock::FakeClock;
    use tokio::sync::mpsc::error::TryRecvError;
    use tokio::sync::mpsc::unbounded_channel;

    use super::{PING_EVERY, Read, ReadEnd, SILENT_WITHIN, fake_node_socket, read_into};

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
        let reader = tokio::spawn(read_into(stream, tx, read, None));
        peer.send(Ok("ping")).unwrap();
        peer.send(Ok("hello")).unwrap();
        assert_eq!(rx.recv().await.as_deref(), Some("hello"));
        // Whoever held the wire dropped it: the reader ends and drops the socket's read half, though the peer is
        // silent and never closes.
        drop(rx);
        assert_eq!(reader.await.unwrap(), ReadEnd::Dropped);
        assert!(peer.is_closed(), "the socket's read half is gone");

        let (peer, stream) = socket();
        let (tx, mut rx) = unbounded_channel();
        let reader = tokio::spawn(read_into(stream, tx, read, None));
        peer.send(Ok("close")).unwrap();
        assert_eq!(reader.await.unwrap(), ReadEnd::Closed);
        assert_eq!(rx.recv().await, None, "a close ends the wire");
        let (peer, stream) = socket();
        let (tx, mut rx) = unbounded_channel();
        let reader = tokio::spawn(read_into(stream, tx, read, None));
        peer.send(Err(())).unwrap();
        assert_eq!(reader.await.unwrap(), ReadEnd::Closed);
        assert_eq!(rx.recv().await, None, "a failure ends the wire");
    }

    /// Let the wire's tasks run until each waits.
    async fn settle() {
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn the_node_pings_every_15_s_and_a_central_silent_for_30_s_ends_its_wire() {
        let clock = FakeClock::new(1_000.0);
        let (mut node, mut central, mut pings) = fake_node_socket(Arc::new(clock.clone()), false);
        assert!(node.send("hello".to_owned()));
        assert_eq!(central.rx.recv().await.as_deref(), Some("hello"));
        assert!(central.send("ack".to_owned()));
        assert_eq!(node.rx.recv().await.as_deref(), Some("ack"));
        settle().await;
        clock.advance(PING_EVERY);
        settle().await;
        assert_eq!(pings.try_recv(), Ok(()), "a ping at 15 s");
        clock.advance(
            SILENT_WITHIN
                .saturating_sub(PING_EVERY)
                .saturating_sub(Duration::from_secs(1)),
        );
        settle().await;
        assert_eq!(
            node.rx.try_recv(),
            Err(TryRecvError::Empty),
            "still up 1 s before the deadline"
        );
        clock.advance(Duration::from_secs(1));
        assert_eq!(
            node.rx.recv().await,
            None,
            "no pong within 30 s: the wire ends"
        );
        assert_eq!(
            central.rx.recv().await,
            None,
            "and its writer stops with it"
        );
    }

    #[tokio::test]
    async fn a_central_that_answers_each_ping_keeps_the_wire_up() {
        let clock = FakeClock::new(1_000.0);
        let (mut node, _central, mut pings) = fake_node_socket(Arc::new(clock.clone()), true);
        for n in 1..=8 {
            settle().await;
            clock.advance(PING_EVERY);
            settle().await;
            assert_eq!(pings.try_recv(), Ok(()), "ping {n}");
        }
        assert_eq!(
            node.rx.try_recv(),
            Err(TryRecvError::Empty),
            "two minutes of pongs and no frame: still up"
        );
    }
}
