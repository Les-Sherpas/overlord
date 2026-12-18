//! What a session's client token (`store::tokens`) opens besides `POST /api/verb`: the allowlisted reads, deny by
//! default, and its own conversation alone.

use std::sync::LazyLock;

use regex::Regex;

use percent_encoding::percent_decode_str;

/// The reads any session may make: what the panel shows. Paths under `/api`.
static ANY: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"^/snapshot$",
        r"^/workspaces$",
        r"^/tickets$",
        r"^/todos$",
        r"^/sessions$",
        r"^/sessions/[^/]+/status$",
        r"^/merge$",
        r"^/processes$",
        r"^/usage/status$",
        r"^/agent-counts$",
        r"^/mimic$",
        r"^/upgrade$",
        r"^/models$",
        // The reads a close condition makes (`routes::conditions`).
        r"^/ticket-states/[^/]+$",
        r"^/merge/slots/[^/]+$",
        r"^/pulls$",
        r"^/tags$",
        r"^/credentials/[^/]+/[^/]+$",
        r"^/nodes/[^/]+$",
        r"^/sessions/[^/]+/turn$",
    ]
    .iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

/// The reads of one session's own conversation and session file: the caller's alone.
static OWN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^/sessions/([^/]+)/(?:transcript|tree|events|models|thinking|commands|last-request)$",
    )
    .ok()
});

/// Whether a condition token (`store::tokens`) may make this read: GET or HEAD of the public reads every session may
/// make, never another session's conversation.
pub fn condition_read_allowed(method: &str, api_path: &str) -> bool {
    matches!(method, "GET" | "HEAD") && ANY.iter().any(|re| re.is_match(api_path))
}

/// Whether `session`'s token may make this read: GET only, deny by default.
pub fn read_allowed(method: &str, api_path: &str, session: &str) -> bool {
    if method != "GET" {
        return false;
    }
    if let Some(own) = OWN.as_ref().and_then(|re| re.captures(api_path)) {
        let name = own.get(1).map_or("", |m| m.as_str());
        return percent_decode_str(name).decode_utf8().ok().as_deref() == Some(session);
    }
    ANY.iter().any(|re| re.is_match(api_path))
}

#[cfg(test)]
mod tests {
    use super::read_allowed;

    #[test]
    fn only_the_listed_gets_and_the_own_conversation_pass() {
        assert!(read_allowed("GET", "/snapshot", "Ann"));
        assert!(read_allowed("GET", "/sessions/Ann/transcript", "Ann"));
        assert!(!read_allowed("GET", "/sessions/Bob/transcript", "Ann"));
        assert!(read_allowed("GET", "/sessions/Ann/last-request", "Ann"));
        assert!(!read_allowed("GET", "/sessions/Bob/last-request", "Ann"));
        assert!(!read_allowed("POST", "/snapshot", "Ann"));
        assert!(!read_allowed("GET", "/settings", "Ann"));
        assert!(!read_allowed("GET", "/sessions/Ann/files", "Ann"));
    }
}
