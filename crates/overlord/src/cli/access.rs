//! Who may ask overlordd to run each verb for them ([`Registry::run_as`](super::Registry::run_as)): every leaf's access
//! class, one table, checked before the verb's own gates (`caller::require_*`, ownership checks), which still run.
//! A leaf the table leaves out fails the registry's build (`registry`), as a stub does.

use overlord_core::Error;
use overlord_db::Db;

use crate::caller::{Principal, profile_in};
use crate::store::sessions::main_name;

/// Who may run a verb through overlordd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Any session, the user, overlordd.
    Any,
    /// The workspace's main session, the user, overlordd.
    Main,
    /// the user and overlordd alone.
    User,
    /// Never through overlordd: it runs where it is typed (overlordd's own host for its administration, the session's
    /// machine for the guard).
    Local,
    /// Typed, it runs where it is typed, as `Local`: it reads a folder of the typist's machine and needs no overlordd
    /// (a plugin repository's CI has none). Through overlordd (a session's MCP tool), any session or the user, as `Any`.
    LocalOrTool,
}

/// The access class of the leaf at `path` (`"subject note"`); `None` for a path the table does not know.
pub fn access_of(path: &str) -> Option<Access> {
    Some(match path {
        "version"
        | "upgrade"
        | "doctor"
        | "notify-sync"
        | "job stats"
        | "job dead"
        | "job requeue"
        | "job untrack"
        | "job enqueue"
        | "backup run"
        | "backup list"
        | "backup status"
        | "backup restore"
        | "secret get"
        | "secret env"
        | "daemon"
        | "omp"
        | "guard check"
        | "guard launches"
        | "guard run-process"
        | "guard process-queueing"
        | "guard process-cancel"
        | "client enroll"
        // It enrolls the machine it runs on as a node of a central: it never reaches this machine's overlordd.
        | "node join"
        // It GETs from overlordd as the client's own token proves it.
        | "api get"
        // They ask overlordd, which has omp run the MCP OAuth logins, as the client's own token proves it.
        | "mcp-auth status"
        | "mcp-auth login"
        | "mcp-auth finish" => Access::Local,

        "subject note"
        | "subject close"
        | "subject depend"
        | "subject block"
        | "subject block-rule"
        | "subject clear-rule"
        | "subject show"
        | "subject list"
        // The ticket's own session retitles it when the panel asks (`swarm/aside.rs`); its handler refuses any other.
        | "subject set-title"
        // `merge call|extend` check the orchestrator in the verb, `merge approve|allow-mass-deletion` the main session or the user, `merge revoke|waive` the orchestrator, the main session
        // or the user; `merge order|attach|review|update|cancel` the slot's own session or the main session.
        | "merge order"
        | "merge attach"
        | "merge review-start"
        | "merge review"
        | "merge update"
        | "merge cancel"
        | "merge status"
        | "merge plan"
        | "merge call"
        | "merge approve"
        | "merge allow-mass-deletion"
        | "merge revoke"
        | "merge waive"
        | "merge extend"
        // `merge admin request` is the asking session's; `merge admin ask` is the main session's or the user's (checked in
        // the verb); `merge admin revoke` ends its own yes, the main session or the user any; `merge admin status` reads the
        // level and every live yes.
        | "merge admin ask"
        | "merge admin request"
        | "merge admin revoke"
        | "merge admin status"
        // `merge push` is the same ladder for a push to a protected branch.
        | "merge push ask"
        | "merge push request"
        | "merge push revoke"
        | "merge push status"
        | "merge train declare"
        | "merge train end"
        | "merge train add"
        | "merge train drop"
        | "review condition"
        | "supervisor show"
        | "supervisor tickets"
        | "table"
        | "status"
        | "id"
        | "whoami"
        | "brief"
        | "guard facts"
        | "guard push-record"
        | "guard grant-spend"
        | "guard queue-request"
        | "guard queue-state"
        | "guard queue-mark"
        | "guard queue-claim"
        | "guard queue-on"
        | "workspaces"
        | "todo list"
        | "todo link"
        | "todo unlink"
        | "todo set-level"
        // Any session files, ends and lists its artifacts: `artifact end` refuses one another session authored.
        | "artifact publish"
        | "artifact end"
        | "artifact list"
        // Any session reads and sets lenses; the verb refuses a dashboard lens unless the main session or the role's switch allows it.
        | "lens set"
        | "lens remove"
        | "lens list"
        | "memory retain"
        | "memory recall"
        | "memory search"
        | "rule list"
        | "rule show"
        | "prompt list"
        | "prompt show"
        | "voice"
        | "config get"
        | "session list"
        // The main session and the session that asked read an ask; the handler refuses any other session.
        | "ask show"
        | "ask list"
        // The caller's own ask, refused unless it is a session placed on a node (checked in the verb).
        | "node ask-approval"
        // A question to the user: the verb admits the main session and the holder of an open ticket.
        | "question ask"
        | "question withdraw"
        // The user's password manager: the verbs admit the user, builders and the main session, and refuse every other
        // session (the orchestrator, documentalists).
        | "credential search"
        | "credential run"
        | "credential get"
        | "credential capture"
        | "credential create"
        | "vault unlock" => Access::Any,

        // A plugin's author checks, lints and renders a folder; each reads that folder and writes nothing of the user's.
        "plugin check" | "plugin lint" | "plugin screenshot" => Access::LocalOrTool,

        "create"
        | "spawn"
        | "wait-joined"
        | "retire"
        | "dispatch"
        | "stop"
        | "restart"
        | "reinject"
        | "init"
        | "rename"
        | "session add"
        | "session retire"
        | "session set-model"
        | "session restart"
        | "main restart"
        | "subject add"
        | "subject assign"
        | "subject reassign"
        | "blocker clear"
        // A parked card is a hold only its owner ends: the main session or the user parks; a ticket session waits.
        | "subject park"
        | "subject set-level"
        | "subject deallocate"
        | "subject rm"
        | "subject aside"
        | "todo add"
        // The handler refuses the user too: it is the main session's close of the todos it recorded, the user has set-state.
        | "todo state"
        | "rule set"
        | "rule clear"
        | "project list"
        | "project rename"
        | "project close"
        | "subject set-project"
        | "role list"
        | "role show"
        | "role set"
        | "role remove"
        | "scout enable"
        | "scout disable"
        | "scout add"
        | "scout remove"
        | "scout sources"
        | "scout show"
        | "scout prefilter-report"
        | "cron list"
        | "cron enable"
        | "cron disable"
        | "cron rm"
        // The user's schedules: an agent's add or edit waits paused for the user (`cron::user`), its resume and run of
        // a proposal are refused in the verb.
        | "schedule list"
        | "schedule add"
        | "schedule edit"
        | "schedule pause"
        | "schedule resume"
        | "schedule rm"
        | "schedule run"
        | "schedule explain"
        | "config set"
        | "config unset"
        | "config models"
        | "notify"
        | "node list"
        | "node spawn"
        | "node send"
        | "node stop"
        | "node choose"
        | "node move"
        | "node sessions"
        // A command on a node, as the node daemon's user: the node runs only its read-only allowlist unattended and asks
        // the user on the node itself for anything else (`node::node_exec`).
        | "node exec"
        // A command on a Mac itself, as its user, outside the node's containers, through its vault node: the verb
        // refuses any other session again, `nodes.host-exec` decides how the Mac confirms it (`cli::host_exec`).
        | "node host-exec"
        | "node host-exec-lock"
        | "panel-read"
        | "vault lock" => Access::Main,

        // A cron's job runs with any payload it is given.
        "cron add"
        | "cron run"
        | "secret list"
        | "secret set"
        | "secret rm"
        | "secret import"
        | "secret history"
        // The user lets the main session make one change; the audit is theirs to read.
        | "secret authorize"
        | "secret audit"
        | "todo postpone"
        | "todo set-title"
        | "todo set-state"
        | "todo undo"
        | "todo hand-off"
        | "todo reply-draft"
        | "todo reply-decide"
        | "todo followups"
        | "todo followup-draft"
        | "todo followup-send"
        | "todo followup-accept"
        | "todo followup-lookup"
        | "todo followup-apply"
        | "todo followup-dismiss"
        | "todo resolve-chats"
        | "todo reset"
        | "prompt set"
        | "prompt unset"
        | "restore"
        | "memory init"
        // Which machines run sessions and hold the user's vault is the user's alone: a main session talked into it could
        // add a machine or cut the laptop off.
        | "node enroll"
        | "node revoke" => Access::User,

        _ => return None,
    })
}

/// The access class Vigie's `GET /v1/verbs` gives a leaf (`VerbLeaf.access`): `any`, `main`, `user` or `local`. Vigie
/// releases before spare-cycles/vigie#30 name the user's class `loup`: the same class. `None` for any other word.
#[cfg(test)]
pub fn of_vigie(access: &str) -> Option<Access> {
    Some(match access {
        "any" => Access::Any,
        "main" => Access::Main,
        "user" | "loup" => Access::User,
        "local" => Access::Local,
        _ => return None,
    })
}

/// What a leaf reads on its client's side, sent with the verb (`client`): overlordd never reads its stdin, its
/// files or its checkout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientInputs {
    /// Options naming a file whose contents the verb reads; `-` is stdin.
    pub files: &'static [&'static str],
    /// The flag that makes the verb read stdin (`--stdin`).
    pub stdin_flag: Option<&'static str>,
    /// The verb always reads its stdin (one JSON request).
    pub stdin: bool,
    /// The verb reads a secret value: stdin, or prompted without echo on a terminal.
    pub secret: bool,
    /// The verb reads the checkout's `origin` when no `--repo` names the repository.
    pub origin: bool,
}

/// What the leaf at `path` reads on its client's side; nothing for most. The client always sends its working
/// directory.
pub fn client_inputs(path: &str) -> ClientInputs {
    let none = ClientInputs::default();
    match path {
        "dispatch" => ClientInputs {
            files: &["bodyFile"],
            ..none
        },
        "memory retain" => ClientInputs {
            files: &["file"],
            ..none
        },
        // The captured value: the client's stdin (`--value-file -`), never an argument.
        "credential capture" => ClientInputs {
            files: &["valueFile"],
            ..none
        },
        "schedule add" | "schedule edit" => ClientInputs {
            files: &["promptFile"],
            ..none
        },
        "config set" | "prompt set" => ClientInputs {
            stdin_flag: Some("stdin"),
            ..none
        },
        "secret set" => ClientInputs {
            secret: true,
            ..none
        },
        "subject block-rule" => ClientInputs {
            stdin: true,
            ..none
        },
        "merge order" | "merge train declare" => ClientInputs {
            origin: true,
            ..none
        },
        _ => none,
    }
}

/// Refused unless `principal` may run the leaf `path` of class `access`. `key` is the verb's workspace (a keyed
/// verb's), else the session's own: a session acts in its own workspace alone, and the main session is that workspace's.
pub fn check_access(
    path: &str,
    access: Access,
    principal: &Principal,
    db: Option<&Db>,
    key: Option<&str>,
) -> Result<(), Error> {
    let (name, workspace) = match principal {
        Principal::User | Principal::System => {
            return match access {
                Access::Local => Err(local(path)),
                Access::Any | Access::LocalOrTool | Access::Main | Access::User => Ok(()),
            };
        }
        Principal::Session { name, workspace } => (name, workspace),
    };
    if let Some(key) = key
        && key != workspace
    {
        return Err(Error::refused(format!(
            "{name} acts in its own workspace {workspace}, not in {key}"
        )));
    }
    let session = (name, workspace.as_str());
    match access {
        Access::Any | Access::LocalOrTool => Ok(()),
        Access::Local => Err(local(path)),
        Access::User => Err(Error::refused(format!(
            "only the user runs `overlord {path}` (you are {})",
            session.0
        ))),
        Access::Main => {
            let Some(db) = db else {
                return Err(Error::refused(format!(
                    "only the main session or the user runs `overlord {path}` (you are {})",
                    session.0
                )));
            };
            if profile_in(db, session.1, session.0)?.is_some_and(|(_, main)| main) {
                return Ok(());
            }
            let main = main_name(db, session.1)?;
            Err(Error::refused(format!(
                "only {main}, this workspace's main session, runs `overlord {path}` (you are {}): message it (`write` to its `agent://<pid>`)",
                session.0
            )))
        }
    }
}

fn local(path: &str) -> Error {
    Error::refused(format!(
        "`overlord {path}` runs where it is typed, never through overlordd"
    ))
}

#[cfg(test)]
mod tests {
    use super::{Access, access_of};

    #[test]
    fn the_brief_verbs_are_any_sessions_and_the_admin_verbs_never_go_through_overlordd() {
        for path in ["subject note", "merge order", "merge review"] {
            assert_eq!((path, access_of(path)), (path, Some(Access::Any)));
        }
        for path in ["daemon", "backup run", "secret get", "guard check"] {
            assert_eq!((path, access_of(path)), (path, Some(Access::Local)));
        }
        for path in ["plugin check", "plugin lint", "plugin screenshot"] {
            assert_eq!((path, access_of(path)), (path, Some(Access::LocalOrTool)));
        }
        assert_eq!(access_of("dispatch"), Some(Access::Main));
        assert_eq!(access_of("schedule add"), Some(Access::Main));
        assert_eq!(access_of("schedule run"), Some(Access::Main));
        assert_eq!(access_of("secret set"), Some(Access::User));
        assert_eq!(access_of("restore"), Some(Access::User));
        assert_eq!(access_of("no such verb"), None);
    }

    #[test]
    fn commands_on_a_mac_are_the_main_session_s_and_the_user_s_alone() {
        for path in ["node host-exec", "node host-exec-lock"] {
            assert_eq!((path, access_of(path)), (path, Some(Access::Main)));
        }
    }

    #[test]
    fn enrolling_and_revoking_a_node_are_the_user_s_and_never_the_main_session_s() {
        for path in ["node enroll", "node revoke"] {
            assert_eq!((path, access_of(path)), (path, Some(Access::User)));
        }
    }
}
