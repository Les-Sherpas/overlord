//! Age encryption of backup archives to the host's one key pair (`crate::secrets::age`), streamed
//! file to file: binary age v1 to one X25519 recipient, what `age-encryption` writes and reads.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write as _};
use std::path::Path;
use std::str::FromStr as _;

use overlord_core::Env;

use super::{Failure, io_at};
use crate::secrets::age::recipient;

/// `plain` sealed to [`recipient`] into `out`.
pub fn encrypt_file(env: &Env, plain: &Path, out: &Path) -> Result<(), Failure> {
    let to = recipient(env)?;
    #[expect(
        deprecated,
        reason = "the host recipient is an existing X25519 key shared with sops and age-encryption; an age::pq recipient would not open its files"
    )]
    let parsed = age::x25519::Recipient::from_str(&to)
        .map_err(|e| Failure::Other(format!("{to} is no age recipient: {e}")))?;
    let parsed: &dyn age::Recipient = &parsed;
    let encryptor = age::Encryptor::with_recipients(std::iter::once(parsed))
        .map_err(|e| Failure::Other(e.to_string()))?;
    let mut source = File::open(plain).map_err(|e| io_at(plain, &e))?;
    let sink = File::create(out).map_err(|e| io_at(out, &e))?;
    let mut writer = encryptor
        .wrap_output(BufWriter::new(sink))
        .map_err(|e| io_at(out, &e))?;
    std::io::copy(&mut source, &mut writer).map_err(|e| io_at(out, &e))?;
    writer
        .finish()
        .and_then(|mut inner| inner.flush())
        .map_err(|e| io_at(out, &e))
}

/// `enc` opened with any of `keys` into `plain`. A key that is no identity fails as itself (TS `addIdentity`, before
/// the decrypt); any later failure is `cannot decrypt <source>: <why>`.
pub fn decrypt_file(
    source: &str,
    enc: &Path,
    plain: &Path,
    keys: &[String],
) -> Result<(), Failure> {
    let identities: Vec<age::x25519::Identity> = keys
        .iter()
        .map(|k| age::x25519::Identity::from_str(k).map_err(|e| Failure::Other(e.to_owned())))
        .collect::<Result<_, _>>()?;
    let open = || -> Result<(), String> {
        let file = File::open(enc).map_err(|e| e.to_string())?;
        let decryptor =
            age::Decryptor::new_buffered(BufReader::new(file)).map_err(|e| e.to_string())?;
        let mut reader = decryptor
            .decrypt(identities.iter().map(|id| -> &dyn age::Identity { id }))
            .map_err(|e| e.to_string())?;
        let mut sink = BufWriter::new(File::create(plain).map_err(|e| e.to_string())?);
        std::io::copy(&mut reader, &mut sink).map_err(|e| e.to_string())?;
        sink.flush().map_err(|e| e.to_string())
    };
    open().map_err(|why| Failure::Backup(format!("cannot decrypt {source}: {why}")))
}
