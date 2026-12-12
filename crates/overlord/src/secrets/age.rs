//! The host's one age key pair, the recipient everything is
//! sealed to (backup archives, the secrets store) and the identity that opens it. The identity lives in the sops key
//! file, never beside the db. The format is `age-encryption`'s: binary (unarmored) age v1 files to X25519 recipients.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use overlord_core::{Env, Error};

use crate::config::daemon::daemon_setting;

/// The recipient a value or an archive is sealed to: `backup.recipient` (overlordd.json, else
/// `$OVERLORD_BACKUP_RECIPIENT`), else the public half of the first identity in the identity file ([`identity_path`]):
/// the installing user's own key, never a built-in one. Refused, naming both fixes, when neither is there; the key
/// file fix differs for a file that is missing (create it) and one that exists and holds no identity (append to it).
pub fn recipient(env: &Env) -> Result<String, Error> {
    if let Some(to) = recipient_or_none(env)? {
        return Ok(to);
    }
    let (path, held) = identity_file(env, None)?;
    let fix = match held {
        IdentityFile::Missing => format!(
            "create the age key pair it defaults to (`age-keygen -o {}`)",
            path.display()
        ),
        // `age-keygen -o` refuses an existing file, so the identity is appended.
        IdentityFile::Empty | IdentityFile::Keys(_) => format!(
            "add an age identity to {}, which exists and holds none (`age-keygen >> {}`)",
            path.display(),
            path.display()
        ),
    };
    Err(Error::refused(format!(
        "no backup recipient: set backup.recipient (`overlord config set backup.recipient age1…`), or {fix}"
    )))
}

/// [`recipient`], none when neither the setting nor an identity in the identity file names one.
pub fn recipient_or_none(env: &Env) -> Result<Option<String>, Error> {
    if let Some(set) = daemon_setting(env, "OVERLORD_BACKUP_RECIPIENT")? {
        return Ok(Some(set));
    }
    match identity_file(env, None)?.1 {
        IdentityFile::Keys(keys) => Ok(keys.iter().find_map(|key| recipient_of(key))),
        IdentityFile::Missing | IdentityFile::Empty => Ok(None),
    }
}

/// Whether `text` is an age X25519 recipient (`age1` and 58 bech32 characters).
pub fn is_recipient(text: &str) -> bool {
    text.len() == 62
        && text.starts_with("age1")
        && text
            .bytes()
            .skip(4)
            .all(|b| b"023456789acdefghjklmnpqrstuvwxyz".contains(&b))
}

/// The identity file: `file`, else `backup.identity` (overlordd.json, else `$SOPS_AGE_KEY_FILE`), else sops' default
/// `~/.config/sops/age/keys.txt`.
pub fn identity_path(env: &Env, file: Option<&Path>) -> Result<PathBuf, Error> {
    if let Some(file) = file.filter(|f| !f.as_os_str().is_empty()) {
        return Ok(file.to_path_buf());
    }
    Ok(daemon_setting(env, "SOPS_AGE_KEY_FILE")?.map_or_else(
        || env.home().join(".config/sops/age/keys.txt"),
        PathBuf::from,
    ))
}

/// What the identity file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityFile {
    /// No file at the path.
    Missing,
    /// A file with no line that is an age X25519 identity.
    Empty,
    /// The file's identity lines, each one an age X25519 identity, in file order; never empty.
    Keys(Vec<String>),
}

/// The identity file ([`identity_path`]) and what it holds. A line that looks like an identity and does not parse as
/// one is left out: it opens nothing. A file that exists and cannot be read is an error.
pub fn identity_file(env: &Env, file: Option<&Path>) -> Result<(PathBuf, IdentityFile), Error> {
    let path = identity_path(env, file)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok((path, IdentityFile::Missing));
        }
        Err(e) => return Err(Error::internal(format!("{}: {e}", path.display()))),
    };
    let keys: Vec<String> = text
        .split('\n')
        .map(str::trim)
        .filter(|line| line.starts_with("AGE-SECRET-KEY-") && recipient_of(line).is_some())
        .map(str::to_owned)
        .collect();
    let held = if keys.is_empty() {
        IdentityFile::Empty
    } else {
        IdentityFile::Keys(keys)
    };
    Ok((path, held))
}

/// The identities of the identity file ([`identity_file`]); refused when it is missing or holds none.
pub fn identities(env: &Env, file: Option<&Path>) -> Result<Vec<String>, Error> {
    match identity_file(env, file)? {
        (_, IdentityFile::Keys(keys)) => Ok(keys),
        (path, IdentityFile::Missing) => Err(Error::refused(format!(
            "no age identity: {} is missing",
            path.display()
        ))),
        (path, IdentityFile::Empty) => Err(Error::refused(format!(
            "no age identity in {}",
            path.display()
        ))),
    }
}

/// The recipient an identity line opens for; none when the line is no identity.
pub fn recipient_of(identity: &str) -> Option<String> {
    age::x25519::Identity::from_str(identity)
        .ok()
        .map(|id| id.to_public().to_string())
}

/// `plain` as one binary age file to `to`.
pub fn seal_to(to: &str, plain: &[u8]) -> Result<Vec<u8>, Error> {
    #[expect(
        deprecated,
        reason = "the host recipient is an existing X25519 key shared with sops and age-encryption; an age::pq recipient would not open its files"
    )]
    let recipient = age::x25519::Recipient::from_str(to)
        .map_err(|e| Error::refused(format!("{to} is no age recipient: {e}")))?;
    let recipient: &dyn age::Recipient = &recipient;
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(recipient)).map_err(Error::internal)?;
    let mut out = Vec::with_capacity(plain.len() + 256);
    let mut writer = encryptor.wrap_output(&mut out)?;
    writer.write_all(plain)?;
    writer.finish()?;
    Ok(out)
}

/// Why an age file did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CannotOpen(pub String);

/// `sealed` opened with any of `identities`.
pub fn open_with(identities: &[String], sealed: &[u8]) -> Result<Vec<u8>, CannotOpen> {
    let parsed: Vec<age::x25519::Identity> = identities
        .iter()
        .filter_map(|line| age::x25519::Identity::from_str(line).ok())
        .collect();
    let decryptor = age::Decryptor::new_buffered(sealed).map_err(|e| CannotOpen(e.to_string()))?;
    let mut reader = decryptor
        .decrypt(parsed.iter().map(|id| -> &dyn age::Identity { id }))
        .map_err(|e| CannotOpen(e.to_string()))?;
    let mut plain = Vec::new();
    reader
        .read_to_end(&mut plain)
        .map_err(|e| CannotOpen(e.to_string()))?;
    Ok(plain)
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::Env;
    use tempfile::TempDir;

    use super::{
        IdentityFile, identities, identity_file, open_with, recipient, recipient_of,
        recipient_or_none, seal_to,
    };

    /// The recipient of a key pair made for one test and thrown away: a host that can seal, for a test that never opens.
    pub(crate) fn throwaway_recipient() -> String {
        #[expect(
            deprecated,
            reason = "the code under test seals to X25519 recipients only, so test keys are X25519"
        )]
        let identity = age::x25519::Identity::generate();
        identity.to_public().to_string()
    }

    /// A throwaway key pair: its identity file in a temp dir, and an environment sealing to it and opening with it.
    pub(crate) struct Keys {
        pub dir: TempDir,
        pub recipient: String,
        pub env: Env,
    }

    impl Keys {
        pub(crate) fn new() -> Keys {
            let dir = tempfile::tempdir().unwrap();
            #[expect(
                deprecated,
                reason = "the code under test opens X25519 identities only, so test keys are X25519"
            )]
            let identity = age::x25519::Identity::generate();
            let recipient = identity.to_public().to_string();
            let file = dir.path().join("keys.txt");
            std::fs::write(
                &file,
                format!(
                    "# test key\n{}\n",
                    age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
                ),
            )
            .unwrap();
            let env = Env::empty()
                .with("HOME", dir.path().join("home").to_string_lossy())
                .with(
                    "OVERLORD_DAEMON_CONFIG",
                    dir.path().join("overlordd.json").to_string_lossy(),
                )
                .with("SOPS_AGE_KEY_FILE", file.to_string_lossy())
                .with("OVERLORD_BACKUP_RECIPIENT", recipient.as_str());
            Keys {
                dir,
                recipient,
                env,
            }
        }
    }

    #[test]
    fn a_key_pair_seals_and_opens_and_names_its_recipient() {
        let keys = Keys::new();
        assert_eq!(recipient(&keys.env).unwrap(), keys.recipient);
        let ids = identities(&keys.env, None).unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(
            recipient_of(&ids[0]).as_deref(),
            Some(keys.recipient.as_str())
        );
        let sealed = seal_to(&keys.recipient, b"plain").unwrap();
        assert!(sealed.starts_with(b"age-encryption.org/v1\n"));
        assert_eq!(open_with(&ids, &sealed).unwrap(), b"plain");
        let other = Keys::new();
        assert!(open_with(&identities(&other.env, None).unwrap(), &sealed).is_err());
    }

    #[test]
    fn a_missing_or_empty_identity_file_is_refused() {
        let keys = Keys::new();
        let absent = keys.dir.path().join("absent.txt");
        let e = identities(&keys.env, Some(&absent)).unwrap_err();
        assert!(e.message().contains("is missing"), "{e:?}");
        let empty = keys.dir.path().join("empty.txt");
        std::fs::write(&empty, "# no identity here\n").unwrap();
        let e = identities(&keys.env, Some(&empty)).unwrap_err();
        assert!(e.message().starts_with("no age identity in"), "{e:?}");
    }

    #[test]
    fn a_line_that_looks_like_an_identity_and_is_none_leaves_the_file_empty() {
        let keys = Keys::new();
        let bogus = keys.dir.path().join("bogus.txt");
        std::fs::write(&bogus, "AGE-SECRET-KEY-1NOTAKEY\n").unwrap();
        assert_eq!(
            identity_file(&keys.env, Some(&bogus)).unwrap(),
            (bogus.clone(), IdentityFile::Empty)
        );
        let absent = keys.dir.path().join("absent.txt");
        assert_eq!(
            identity_file(&keys.env, Some(&absent)).unwrap().1,
            IdentityFile::Missing
        );
    }

    #[test]
    fn a_key_file_that_exists_and_holds_no_identity_is_told_to_append_one_not_to_create_it() {
        let keys = Keys::new();
        let file = keys.env.get("SOPS_AGE_KEY_FILE").unwrap().to_owned();
        std::fs::write(&file, "# no identity here\n").unwrap();
        let env = unset(&keys);
        assert_eq!(recipient_or_none(&env).unwrap(), None);
        let e = recipient(&env).unwrap_err();
        assert!(
            e.message()
                .starts_with("no backup recipient: set backup.recipient")
                && e.message()
                    .contains(&format!("{file}, which exists and holds none"))
                && e.message().contains(&format!("`age-keygen >> {file}`"))
                && !e.message().contains("age-keygen -o"),
            "{e:?}"
        );
    }

    /// `keys`' environment without `$OVERLORD_BACKUP_RECIPIENT`: only the identity file and overlordd.json name one.
    fn unset(keys: &Keys) -> Env {
        Env::empty()
            .with("HOME", keys.dir.path().join("home").to_string_lossy())
            .with(
                "OVERLORD_DAEMON_CONFIG",
                keys.dir.path().join("overlordd.json").to_string_lossy(),
            )
            .with(
                "SOPS_AGE_KEY_FILE",
                keys.env.get("SOPS_AGE_KEY_FILE").unwrap(),
            )
    }

    #[test]
    fn a_fresh_install_without_a_key_seals_to_no_one_and_says_how_to_get_one() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_string_lossy())
            .with(
                "OVERLORD_DAEMON_CONFIG",
                dir.path().join("overlordd.json").to_string_lossy(),
            );
        assert_eq!(recipient_or_none(&env).unwrap(), None);
        let e = recipient(&env).unwrap_err();
        let keys_txt = dir.path().join(".config/sops/age/keys.txt");
        assert!(
            e.message()
                .starts_with("no backup recipient: set backup.recipient")
                && e.message()
                    .contains(&format!("age-keygen -o {}", keys_txt.display())),
            "{e:?}"
        );
    }

    #[test]
    fn an_unset_recipient_is_the_first_identity_of_the_users_own_key_file() {
        let keys = Keys::new();
        assert_eq!(recipient(&unset(&keys)).unwrap(), keys.recipient);
        let other = Keys::new();
        let file = keys.env.get("SOPS_AGE_KEY_FILE").unwrap();
        let mine = std::fs::read_to_string(file).unwrap();
        let theirs = std::fs::read_to_string(other.env.get("SOPS_AGE_KEY_FILE").unwrap()).unwrap();
        std::fs::write(file, format!("{mine}{theirs}")).unwrap();
        assert_eq!(recipient(&unset(&keys)).unwrap(), keys.recipient);
    }

    #[test]
    fn an_install_that_set_its_recipient_keeps_it_whatever_its_key_file_holds() {
        let keys = Keys::new();
        let other = Keys::new();
        std::fs::write(
            keys.dir.path().join("overlordd.json"),
            format!(
                "{{\"OVERLORD_BACKUP_RECIPIENT\": \"{}\"}}\n",
                other.recipient
            ),
        )
        .unwrap();
        assert_eq!(recipient(&unset(&keys)).unwrap(), other.recipient);
    }
}
