//! Why a call to Mimic gave nothing, in the words `preflight`, `doctor --host`, a failed one-shot and the setup say.

use std::fmt;

use overlord_core::Error;

/// What went wrong between overlordd and Mimic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MimicError {
    /// `mimic.url` or the key is not set: `missing` names which row.
    NotConfigured { missing: &'static str },
    /// The configuration cannot be read (a malformed `overlordd.json`, an unreadable key file, no HTTP client).
    Config(String),
    /// Nothing answered at `url`, or what answered is not Mimic's JSON: `why`.
    Unreachable { url: String, why: String },
    /// No Mimic control API on this host: `path`, its `control.json`, is absent.
    NoControl { path: String },
    /// Mimic answered `status`; `text` is `"<status> <type>: <message>"`.
    Status {
        url: String,
        status: u16,
        text: String,
    },
    /// The hub refused overlordd's key on its instance admin: the key is not one of its admin instance keys.
    NotAdmin { url: String },
    /// Mimic at `url` serves no hub instance admin: it is no hub, or older than the instance routes.
    NoInstanceAdmin { url: String },
}

impl MimicError {
    /// The HTTP status Mimic answered, when it answered one.
    pub fn status(&self) -> Option<u16> {
        match self {
            MimicError::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Mimic answers and takes the key but has no Claude account to serve with: proxyd answers its model routes 503
    /// "the hub has no account connected" (a hub) or "Mimic has no account connected" (a Mac's Mimic).
    pub fn is_no_account(&self) -> bool {
        matches!(self, MimicError::Status { status: 503, text, .. } if text.contains(NO_ACCOUNT))
    }

    /// The message: `Mimic unreachable at <url>: <why>`, `Mimic at <url> refused its key (<status>)`, …
    pub fn report(&self) -> String {
        self.to_string()
    }
}

/// The words proxyd's 503 carries when its pool is empty, on a hub and on a Mac alike.
const NO_ACCOUNT: &str = "has no account connected";

impl fmt::Display for MimicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MimicError::NotConfigured { missing } => write!(
                f,
                "Mimic is not set up: give overlord its address and key ({missing}) in Settings › Models, or with `overlord config set --id {missing}`"
            ),
            MimicError::Config(why) => f.write_str(why),
            MimicError::Unreachable { url, why } => write!(f, "Mimic unreachable at {url}: {why}"),
            MimicError::NoControl { path } => {
                write!(f, "Mimic's control API is not on this host: no {path}")
            }
            MimicError::NotAdmin { url } => write!(
                f,
                "Mimic at {url} refused overlord's key for its hub instances: overlord's Mimic key must be an admin instance key of the hub (`proxyd hub instance add <name> --admin` on the server)"
            ),
            MimicError::NoInstanceAdmin { url } => write!(
                f,
                "Mimic at {url} mints no hub instance keys (no /control/hub/instances): it must be a Mimic hub recent enough to serve them"
            ),
            MimicError::Status {
                url,
                status: 401 | 403,
                ..
            } => {
                write!(f, "Mimic at {url} refused its key: set the key again")
            }
            e @ MimicError::Status { url, .. } if e.is_no_account() => write!(
                f,
                "Mimic at {url} has no Claude account connected: connect one in Settings › Models (or `overlord-stack mimic-login` on a server's compose stack)"
            ),
            MimicError::Status { url, text, .. } => write!(f, "Mimic at {url} answered {text}"),
        }
    }
}

impl std::error::Error for MimicError {}

impl From<MimicError> for Error {
    fn from(e: MimicError) -> Error {
        Error::refused(e.report())
    }
}
