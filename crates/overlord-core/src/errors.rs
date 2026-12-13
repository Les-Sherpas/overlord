//! The refusals a verb reports instead of crashing, and their exit codes.

use std::path::Path;

use serde_json::{Map, Value};

/// The most of an error's text a db column keeps.
pub const ERROR_TEXT_MAX: usize = 2000;

/// What went wrong. Every variant but [`Error::Internal`] is a refusal: the CLI prints it as JSON on stdout
/// (`{"error": …}`, or `{"needs": …, …detail}`) and exits with its code; nothing was done past that point.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// A request refused as stated: exit 1, or the code a narrower refusal names (2 or 3).
    Refused { message: String, exit_code: i32 },
    /// Stopped before acting because a person must choose: `{"needs": …, …detail}`, exit 2.
    NeedsHuman {
        message: String,
        detail: Map<String, Value>,
    },
    /// A source that cannot be read now (missing key, auth refused): reported, never a crash.
    Skipped(String),
    /// What the request names does not exist: the API answers it 404.
    NotFound(String),
    /// A service it needs is not configured or not reachable: the API answers it 503.
    Unavailable(String),
    /// A request sent whose answer never came (a timeout, a connection dropped before the answer): it may have been
    /// carried out, so it is never retried blind. The API answers it 504.
    Unanswered(String),
    /// Not a refusal: a bug or a failed syscall, which TS lets crash the process (exit 1).
    Internal(String),
}

impl Error {
    /// A plain refusal, exit 1.
    pub fn refused(message: impl Into<String>) -> Error {
        Error::Refused {
            message: message.into(),
            exit_code: 1,
        }
    }

    /// A refusal with its own exit code (TS subclasses of `Refused` with `exitCode` 2 or 3).
    pub fn refused_with(message: impl Into<String>, exit_code: i32) -> Error {
        Error::Refused {
            message: message.into(),
            exit_code,
        }
    }

    pub fn needs_human(message: impl Into<String>, detail: Map<String, Value>) -> Error {
        Error::NeedsHuman {
            message: message.into(),
            detail,
        }
    }

    /// Anything that is not a refusal, by its text.
    pub fn internal(e: impl std::fmt::Display) -> Error {
        Error::Internal(e.to_string())
    }

    /// An io failure on `path`, naming it (the OS message does not): `<path>: <message>`.
    pub fn io(path: &Path, e: &std::io::Error) -> Error {
        Error::internal(format!("{}: {e}", path.display()))
    }

    pub fn message(&self) -> &str {
        match self {
            Error::Refused { message, .. }
            | Error::NeedsHuman { message, .. }
            | Error::Skipped(message)
            | Error::NotFound(message)
            | Error::Unavailable(message)
            | Error::Unanswered(message)
            | Error::Internal(message) => message,
        }
    }

    /// The process exit code a verb ends with on this error.
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Refused { exit_code, .. } => *exit_code,
            Error::NeedsHuman { .. } => 2,
            Error::Skipped(_)
            | Error::NotFound(_)
            | Error::Unavailable(_)
            | Error::Unanswered(_)
            | Error::Internal(_) => 1,
        }
    }

    /// Whether the CLI reports it as JSON on stdout (all but `Internal`).
    pub fn is_refusal(&self) -> bool {
        !matches!(self, Error::Internal(_))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::internal(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::internal(e)
    }
}

#[cfg(feature = "sqlite")]
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::internal(e)
    }
}

/// One value out of a fixed list, or the refusal every caller was writing by hand: `<field> <value>: one of a, b, c`.
/// `shown` is the value as the caller wants it printed; `None` prints it JSON-quoted (`JSON.stringify`).
pub fn one_of<'a>(
    value: &str,
    allowed: &[&'a str],
    field: &str,
    shown: Option<&str>,
) -> Result<&'a str, Error> {
    if let Some(found) = allowed.iter().find(|candidate| **candidate == value) {
        return Ok(found);
    }
    let shown = shown.map_or_else(|| Value::from(value).to_string(), str::to_owned);
    Err(Error::refused(format!(
        "{field} {shown}: one of {}",
        allowed.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::{Error, one_of};
    use serde_json::{Map, Value};

    #[test]
    fn one_of_gives_the_allowed_value_or_names_the_list() {
        assert_eq!(one_of("b", &["a", "b"], "--x", None), Ok("b"));
        assert_eq!(
            one_of("c\"", &["a", "b"], "--x", None),
            Err(Error::refused(r#"--x "c\"": one of a, b"#))
        );
        assert_eq!(
            one_of("c", &["a", "b"], "--x", Some("'c'")),
            Err(Error::refused("--x 'c': one of a, b"))
        );
    }

    #[test]
    fn exit_codes_follow_the_refusal_kind() {
        let mut detail = Map::new();
        detail.insert("candidates".into(), Value::from(vec!["A", "B"]));
        let needs = Error::needs_human("pick one", detail.clone());
        assert_eq!((needs.exit_code(), needs.message()), (2, "pick one"));
        assert_eq!(
            needs,
            Error::NeedsHuman {
                message: "pick one".into(),
                detail
            }
        );
        assert_eq!(Error::refused("no").exit_code(), 1);
        assert_eq!(Error::refused_with("busy", 3).exit_code(), 3);
        for e in [
            Error::Skipped("s".into()),
            Error::NotFound("n".into()),
            Error::Unavailable("u".into()),
        ] {
            assert_eq!((e.exit_code(), e.is_refusal()), (1, true));
        }
        let bug = Error::internal("bug");
        assert_eq!(
            (bug.exit_code(), bug.is_refusal(), bug.to_string()),
            (1, false, "bug".to_owned())
        );
    }
}
