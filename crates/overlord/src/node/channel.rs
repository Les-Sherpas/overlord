//! An uplink's sealed channel (docs/design/distributed-overlord/README.md section 3): the central's long-term key
//! ([`CentralKey`]), which its nodes pin, the ephemeral X25519 keys of one handshake ([`Ephemeral`]), and the wire both
//! ends seal every message on once the handshake is done ([`sealed`]).
//!
//! The handshake binds the channel at the application layer, end to end: TLS may end before overlordd (`tailscale
//! serve`), so a TLS exporter would bind nothing past it. Each end proves its long-term key over the [`Handshake`]
//! transcript, which holds both ephemeral keys; both derive one AES-256-GCM key per direction with HKDF-SHA256 from
//! the X25519 secret, salted with the transcript's SHA-256. Whoever relays the connection without the central's key
//! or the node's sees sealed bytes only, and cannot answer for either end.
//!
//! A sealed message is base64url without padding of the AES-256-GCM ciphertext and tag of one plaintext message. Its
//! nonce is never sent: each direction counts its messages from 0, and a message opens under the next count alone. A
//! message tampered with, replayed, reordered or dropped fails to open, and the channel closes.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_node_proto::MAJOR;
use overlord_node_proto::enroll::{
    CentralPublicKey, ChallengeAccept, EphemeralKey, Handshake, Signature,
};

use super::wire::Wire;
use crate::config::daemon::write_private;

/// The central's long-term Ed25519 key pair: its public half is what its nodes pin, its private half signs each
/// handshake's [`ChallengeAccept`]. `Debug` shows the public half alone.
pub struct CentralKey {
    pair: Ed25519KeyPair,
    public: CentralPublicKey,
}

impl std::fmt::Debug for CentralKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CentralKey")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

impl CentralKey {
    /// A fresh key pair that lives in this process alone.
    pub fn generate() -> Result<CentralKey, Error> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|e| Error::internal(format!("central key: {e}")))?;
        CentralKey::from_pkcs8(pkcs8.as_ref())
    }

    fn from_pkcs8(pkcs8: &[u8]) -> Result<CentralKey, Error> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| {
            Error::refused(format!("central key: not an Ed25519 PKCS#8 key pair: {e}"))
        })?;
        let public = CentralPublicKey(URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()));
        Ok(CentralKey { pair, public })
    }

    /// The key pair `path` holds (PKCS#8 v2, base64url without padding), created 0600 when there is none. Refused when
    /// the file is readable or writable by anyone but its owner, or holds no key pair: the central never signs with a
    /// key others could have read, nor replaces one its nodes pinned.
    pub fn load_or_create(path: &Path) -> Result<CentralKey, Error> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mode = std::fs::metadata(path)?.permissions().mode();
                if mode & 0o077 != 0 {
                    return Err(Error::refused(format!(
                        "{}: the central's key is open to others (mode {:o}): `chmod 600 {}`",
                        path.display(),
                        mode & 0o777,
                        path.display()
                    )));
                }
                let pkcs8 = URL_SAFE_NO_PAD.decode(text.trim()).map_err(|e| {
                    Error::refused(format!(
                        "{}: not the central's key (base64url): {e}; its nodes pinned the key it held, so restore it",
                        path.display()
                    ))
                })?;
                CentralKey::from_pkcs8(&pkcs8)
                    .map_err(|e| Error::refused(format!("{}: {}", path.display(), e.message())))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => CentralKey::create(path),
            Err(e) => Err(e.into()),
        }
    }

    /// A fresh key pair written to `path`, unless another process wrote one first: the key on disk is the one used.
    fn create(path: &Path) -> Result<CentralKey, Error> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|e| Error::internal(format!("central key: {e}")))?;
        let draft = path.with_extension(format!("new.{}", std::process::id()));
        write_private(
            &draft,
            format!("{}\n", URL_SAFE_NO_PAD.encode(pkcs8.as_ref())).as_bytes(),
        )?;
        // A link publishes the file whole and never over another one.
        let linked = std::fs::hard_link(&draft, path);
        let _ = std::fs::remove_file(&draft);
        match linked {
            Ok(()) => {
                tracing::info!(
                    "central key created at {}: nodes that enroll pin it",
                    path.display()
                );
                CentralKey::from_pkcs8(pkcs8.as_ref())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                CentralKey::load_or_create(path)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn public(&self) -> &CentralPublicKey {
        &self.public
    }

    /// The central's accept of `handshake`: its signature over [`Handshake::central_signed_bytes`].
    pub fn accept(&self, handshake: &Handshake) -> ChallengeAccept {
        let signature = self.pair.sign(&handshake.central_signed_bytes());
        ChallengeAccept {
            v: MAJOR,
            signature: Signature(URL_SAFE_NO_PAD.encode(signature.as_ref())),
        }
    }
}

/// Whether `key` is 32 bytes in base64url without padding: an Ed25519 public key's shape.
pub fn is_central_key(key: &CentralPublicKey) -> bool {
    URL_SAFE_NO_PAD
        .decode(&key.0)
        .is_ok_and(|bytes| bytes.len() == 32)
}

/// Whether `accept` is signed over `handshake` by the private half of `key`.
pub fn verify_accept(
    key: &CentralPublicKey,
    handshake: &Handshake,
    accept: &ChallengeAccept,
) -> bool {
    let (Ok(key), Ok(signature)) = (
        URL_SAFE_NO_PAD.decode(&key.0),
        URL_SAFE_NO_PAD.decode(&accept.signature.0),
    ) else {
        return false;
    };
    aws_lc_rs::signature::UnparsedPublicKey::new(&ED25519, key)
        .verify(&handshake.central_signed_bytes(), &signature)
        .is_ok()
}

/// Which end of the channel this is: it seals with its own direction's key and opens with the other's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Central,
    Node,
}

/// One connection's ephemeral X25519 key: its private half is used once, by [`Ephemeral::agree`].
#[derive(Debug)]
pub struct Ephemeral {
    private: EphemeralPrivateKey,
    public: EphemeralKey,
}

impl Ephemeral {
    pub fn generate() -> Result<Ephemeral, Error> {
        let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
            .map_err(|e| Error::internal(format!("ephemeral key: {e}")))?;
        let public = private
            .compute_public_key()
            .map_err(|e| Error::internal(format!("ephemeral key: {e}")))?;
        Ok(Ephemeral {
            private,
            public: EphemeralKey(URL_SAFE_NO_PAD.encode(public.as_ref())),
        })
    }

    pub fn public(&self) -> &EphemeralKey {
        &self.public
    }

    /// The channel's keys for `side`, from the X25519 secret this key shares with `peer` and the transcript
    /// `handshake`. Refused when `peer` is no X25519 public key.
    pub fn agree(
        self,
        peer: &EphemeralKey,
        handshake: &Handshake,
        side: Side,
    ) -> Result<ChannelKeys, Error> {
        let refused =
            || Error::refused("the peer's ephemeral key is no X25519 public key".to_owned());
        let peer = URL_SAFE_NO_PAD.decode(&peer.0).map_err(|_| refused())?;
        let transcript = digest(&SHA256, &handshake.bytes());
        agreement::agree_ephemeral(
            self.private,
            UnparsedPublicKey::new(&X25519, peer),
            refused(),
            |secret| {
                let prk = Salt::new(HKDF_SHA256, transcript.as_ref()).extract(secret);
                let key = |info: &[u8]| -> Result<LessSafeKey, Error> {
                    let info = [info];
                    let okm = prk
                        .expand(&info, &AES_256_GCM)
                        .map_err(|e| Error::internal(format!("channel key: {e}")))?;
                    Ok(LessSafeKey::new(UnboundKey::from(okm)))
                };
                let to_node = key(TO_NODE)?;
                let to_central = key(TO_CENTRAL)?;
                let (seal, open, seal_label, open_label) = match side {
                    Side::Central => (to_node, to_central, TO_NODE, TO_CENTRAL),
                    Side::Node => (to_central, to_node, TO_CENTRAL, TO_NODE),
                };
                Ok(ChannelKeys {
                    seal: Direction::new(seal, seal_label),
                    open: Direction::new(open, open_label),
                })
            },
        )
    }
}

/// The HKDF info, and each sealed message's associated data, of the central-to-node direction.
const TO_NODE: &[u8] = b"overlord-node/1 sealed central to node";
/// The HKDF info, and each sealed message's associated data, of the node-to-central direction.
const TO_CENTRAL: &[u8] = b"overlord-node/1 sealed node to central";

/// One direction of a channel: its key, its label, and the count of the next message.
struct Direction {
    key: LessSafeKey,
    label: &'static [u8],
    next: u64,
}

impl Direction {
    fn new(key: LessSafeKey, label: &'static [u8]) -> Direction {
        Direction {
            key,
            label,
            next: 0,
        }
    }

    /// The nonce of the next message, its count moved on; `None` once the count is spent.
    fn nonce(&mut self) -> Option<Nonce> {
        let count = self.next;
        self.next = count.checked_add(1)?;
        let mut nonce = [0_u8; NONCE_LEN];
        let count_at = NONCE_LEN - size_of::<u64>();
        for (byte, count_byte) in nonce.iter_mut().skip(count_at).zip(count.to_be_bytes()) {
            *byte = count_byte;
        }
        Some(Nonce::assume_unique_for_key(nonce))
    }

    fn seal(&mut self, text: String) -> Option<String> {
        let nonce = self.nonce()?;
        let mut bytes = text.into_bytes();
        self.key
            .seal_in_place_append_tag(nonce, Aad::from(self.label), &mut bytes)
            .ok()?;
        Some(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn open(&mut self, text: &str) -> Option<String> {
        let nonce = self.nonce()?;
        let mut bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(self.label), &mut bytes)
            .ok()?;
        String::from_utf8(plain.to_vec()).ok()
    }
}

/// One end's keys of a sealed channel: what it seals with, what it opens with. No `Debug` of the keys.
pub struct ChannelKeys {
    seal: Direction,
    open: Direction,
}

impl std::fmt::Debug for ChannelKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelKeys")
            .field("sealed", &self.seal.next)
            .field("opened", &self.open.next)
            .finish_non_exhaustive()
    }
}

/// `wire` sealed with `keys`: what is sent on the returned wire leaves on `wire` sealed, and what arrives on `wire`
/// is opened before it reaches the returned wire. A message that does not open (tampered with, replayed, reordered,
/// after one dropped) ends both: the returned wire's `rx` ends and `wire` is dropped, which closes the connection.
/// As with a plain wire, what was sent before the returned wire's `rx` was dropped still leaves, then the connection
/// closes; once every sender of the returned wire is gone, `wire`'s sender is dropped too and what arrives is still
/// handed on.
pub fn sealed(wire: Wire, keys: ChannelKeys) -> Wire {
    let (mine, theirs) = Wire::pair();
    tokio::spawn(run_sealed(wire, theirs, keys));
    mine
}

async fn run_sealed(raw: Wire, plain: Wire, mut keys: ChannelKeys) {
    let Wire {
        tx: up,
        rx: mut down,
    } = plain;
    let Wire {
        tx: raw_tx,
        rx: mut raw_rx,
    } = raw;
    let mut raw_tx = Some(raw_tx);
    loop {
        tokio::select! {
            // Outbound first: a message sent before the holder let go still leaves.
            biased;
            text = down.recv(), if raw_tx.is_some() => {
                let Some(text) = text else {
                    raw_tx = None;
                    continue;
                };
                let Some(sealed) = keys.seal.seal(text) else {
                    tracing::warn!("node uplink: this channel sealed all it can; closing it");
                    return;
                };
                if raw_tx.as_ref().is_none_or(|tx| tx.send(sealed).is_err()) {
                    return;
                }
            }
            () = up.closed() => return,
            text = raw_rx.recv() => {
                let Some(text) = text else { return };
                let Some(opened) = keys.open.open(&text) else {
                    tracing::warn!(
                        "node uplink: message {} of the peer does not open (tampered with, replayed, reordered or after one dropped); closing the connection",
                        keys.open.next.saturating_sub(1)
                    );
                    return;
                };
                if up.send(opened).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
