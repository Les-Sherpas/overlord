//! The catalog: the named conditions overlordd ships. Each is a script in `crates/overlord/conditions/` that asks
//! overlordd's public API one question ("is it done?") and answers with its exit code: 0 it holds, 1 not yet, 3 it
//! names something that does not exist, 4 it can no longer hold, anything else is a broken script. Its params reach
//! it as `COND_<PARAM>` variables.

/// One catalog condition.
#[derive(Debug, Clone, Copy)]
pub struct CatalogTool {
    /// The name a card names it by: `pr-merged`.
    pub name: &'static str,
    /// A few words for a list.
    pub title: &'static str,
    /// What makes it pass, what makes it fail, and what each param is, in plain words.
    pub description: &'static str,
    /// The params it takes, all required.
    pub params: &'static [&'static str],
    /// The `#!/usr/bin/env python3` script, run after the Python SDK prelude.
    pub script: &'static str,
}

/// Every catalog condition, in the order a list shows them.
pub const CATALOG: &[CatalogTool] = &[
    CatalogTool {
        name: "pr-merged",
        title: "Pull request merged",
        description: "Passes when the pull request is merged. Not yet while it is open. Fails if it was closed \
            without merging. `pr` is the pull request's URL, https://github.com/<owner>/<repo>/pull/<number>.",
        params: &["pr"],
        script: include_str!("../../conditions/pr-merged.py"),
    },
    CatalogTool {
        name: "slot-ready",
        title: "Merge slot ready",
        description: "Passes when the merge slot is ready, called, landing or merged. Not yet while it is still \
            ordered or preparing. Fails if the slot was cancelled or expired. `slot` is the slot's number.",
        params: &["slot"],
        script: include_str!("../../conditions/slot-ready.py"),
    },
    CatalogTool {
        name: "ci-green-on-head",
        title: "Checks green on the pull request's head",
        description: "Passes when every check passed on the pull request's current head commit. Not yet while \
            checks are pending or none have started. Fails when a check failed, naming it. `pr` is the pull \
            request's URL, https://github.com/<owner>/<repo>/pull/<number>.",
        params: &["pr"],
        script: include_str!("../../conditions/ci-green-on-head.py"),
    },
    CatalogTool {
        name: "release-tag-exists",
        title: "Release tag exists",
        description: "Passes when the repository has the tag. Not yet while it does not. `repo` is \
            <owner>/<name>, `tag` the tag's name, for instance v1.4.0.",
        params: &["repo", "tag"],
        script: include_str!("../../conditions/release-tag-exists.py"),
    },
    CatalogTool {
        name: "credential-exists",
        title: "Credential exists",
        description: "Passes when overlord holds a value for the credential; it never reads the value. Not yet \
            while it holds none. `scope` is the credential's scope and `name` its name.",
        params: &["scope", "name"],
        script: include_str!("../../conditions/credential-exists.py"),
    },
    CatalogTool {
        name: "node-version-at-least",
        title: "Node runs at least a version",
        description: "Passes when the node is online and runs a release at least as new as `version`. Not yet \
            while it is offline or older. `node` is the node's name, `version` the lowest release wanted, for \
            instance 0.9.2.",
        params: &["node", "version"],
        script: include_str!("../../conditions/node-version-at-least.py"),
    },
    CatalogTool {
        name: "ticket-closed",
        title: "Ticket closed",
        description: "Passes when the ticket is closed. Not yet while it is open. `ticket` is the ticket's slug.",
        params: &["ticket"],
        script: include_str!("../../conditions/ticket-closed.py"),
    },
    CatalogTool {
        name: "session-turn-started",
        title: "Session started a turn",
        description: "Passes when the session started a turn after this card was raised, so it has seen what \
            happened since. Not yet while its latest turn is older. `session` is the session's name. For the main session \
            acting on your message only: never wait on another session's turn, wait on the thing you need from it \
            (its ticket closed, its pull request merged). A card on a session that is idle with nothing due to wake it \
            shows \"will not fire\" and its holder is told once.",
        params: &["session"],
        script: include_str!("../../conditions/session-turn-started.py"),
    },
];

/// The catalog tool called `name`.
pub fn tool(name: &str) -> Option<&'static CatalogTool> {
    CATALOG.iter().find(|t| t.name == name)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::collections::BTreeMap;

    use overlord_core::Env;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;
    use crate::idleness::probes::{ConditionCall, ProbeRun, run_condition};

    const KEY: &str = "acme";
    const TOKEN: &str = "ovl_c_test";
    const SINCE: f64 = 1_000.0;

    fn pull(state: &str, checks: &str, failed: &[&str]) -> Value {
        json!({"url": "", "state": state, "head": "0123456789abcdef", "merge_commit": if state == "merged" { json!("fedcba9876") } else { Value::Null },
            "checks": checks, "failed": failed})
    }

    /// What overlordd answers a read of `path` (under `/api`) with `query`.
    fn answer(path: &str, query: &BTreeMap<String, String>) -> (u16, Value) {
        let missing = |what: &str| (404, json!({"error": format!("no such {what}")}));
        match path.split('/').collect::<Vec<_>>().as_slice() {
            ["ticket-states", "done-t"] => (
                200,
                json!({"slug": "done-t", "open": false, "closed": "2026-12-18T10:00:00Z", "session": null}),
            ),
            ["ticket-states", "open-t"] => (
                200,
                json!({"slug": "open-t", "open": true, "closed": null, "session": "Ann"}),
            ),
            ["merge", "slots", n] => match *n {
                "1" => (200, json!({"number": 1, "state": "ready"})),
                "2" => (200, json!({"number": 2, "state": "cancelled"})),
                "3" => (200, json!({"number": 3, "state": "ordered"})),
                _ => missing("merge slot"),
            },
            ["pulls"] => match query.get("url").map(String::as_str) {
                Some("https://github.com/o/r/pull/1") => (200, pull("merged", "passed", &[])),
                Some("https://github.com/o/r/pull/2") => (200, pull("open", "pending", &[])),
                Some("https://github.com/o/r/pull/3") => (200, pull("closed", "none", &[])),
                Some("https://github.com/o/r/pull/4") => (200, pull("open", "passed", &[])),
                Some("https://github.com/o/r/pull/5") => {
                    (200, pull("open", "failed", &["build", "lint"]))
                }
                _ => missing("pull request"),
            },
            ["tags"] => match (
                query.get("repo").map(String::as_str),
                query.get("tag").map(String::as_str),
            ) {
                (Some("o/r"), Some("v1")) => (
                    200,
                    json!({"repo": "o/r", "tag": "v1", "exists": true, "sha": "abc123"}),
                ),
                (Some("o/r"), Some(_)) => (
                    200,
                    json!({"repo": "o/r", "tag": "v2", "exists": false, "sha": null}),
                ),
                _ => missing("repository"),
            },
            ["credentials", "ws", "tok"] => {
                (200, json!({"scope": "ws", "name": "tok", "exists": true}))
            }
            ["credentials", "ws", "unset"] => (
                200,
                json!({"scope": "ws", "name": "unset", "exists": false}),
            ),
            ["nodes", "new"] => (
                200,
                json!({"name": "new", "enrolled": true, "online": true, "version": "1.10.0"}),
            ),
            ["nodes", "old"] => (
                200,
                json!({"name": "old", "enrolled": true, "online": true, "version": "1.2.0"}),
            ),
            ["nodes", "off"] => (
                200,
                json!({"name": "off", "enrolled": true, "online": false, "version": "1.10.0"}),
            ),
            ["sessions", "fresh", "turn"] => (
                200,
                json!({"name": "fresh", "status": "working", "turn_started": "2026-12-18T10:00:00Z", "turn_started_ts": SINCE + 10.0}),
            ),
            ["sessions", "stale", "turn"] => (
                200,
                json!({"name": "stale", "status": "idle", "turn_started": "2026-12-18T09:00:00Z", "turn_started_ts": SINCE - 10.0}),
            ),
            ["sessions", "never", "turn"] => (
                200,
                json!({"name": "never", "status": null, "turn_started": null, "turn_started_ts": null}),
            ),
            _ => missing("thing"),
        }
    }

    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let Ok(b) = u8::from_str_radix(&text[i + 1..i + 3], 16)
            {
                out.push(b);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8(out).unwrap()
    }

    /// A public API on a loopback port: bearer token and `project` checked, anything unknown a 404.
    async fn serve() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut chunk = [0u8; 2048];
                    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => raw.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&raw).into_owned();
                    let mut lines = head.lines();
                    let mut words = lines.next().unwrap_or("").split(' ');
                    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                    let authorized = lines
                        .any(|l| l.eq_ignore_ascii_case(&format!("authorization: bearer {TOKEN}")));
                    let (path, query) = target.split_once('?').unwrap_or((target, ""));
                    let query: BTreeMap<String, String> = query
                        .split('&')
                        .filter_map(|pair| pair.split_once('='))
                        .map(|(k, v)| (k.to_owned(), decode(v)))
                        .collect();
                    let (status, body) = match path.strip_prefix("/api/") {
                        _ if method != "GET" || !authorized => (403, json!({"error": "forbidden"})),
                        Some(path) if query.get("project").map(String::as_str) == Some(KEY) => {
                            answer(path, &query)
                        }
                        _ => (403, json!({"error": "forbidden"})),
                    };
                    let body = body.to_string();
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                });
            }
        });
        url
    }

    async fn run(url: &str, name: &str, args: &[(&str, &str)]) -> ProbeRun {
        let args: BTreeMap<String, String> = args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = Env::for_tests().with("OVERLORD_URL", url);
        let call = ConditionCall {
            key: KEY,
            token: TOKEN,
            args: &args,
            since: SINCE,
            timeout_s: 20,
        };
        run_condition(&env, tool(name).unwrap().script, &call).await
    }

    fn kind(run: &ProbeRun) -> &'static str {
        match run {
            ProbeRun::Held(_) => "held",
            ProbeRun::NotYet(_) => "not-yet",
            ProbeRun::Missing(_) => "missing",
            ProbeRun::Failed(_) => "failed",
            ProbeRun::Broken(_) => "broken",
        }
    }

    const PR: &str = "https://github.com/o/r/pull";

    type Case = (&'static str, Vec<(&'static str, String)>, &'static str);

    #[tokio::test]
    async fn every_catalog_tool_answers_by_what_the_public_api_says() {
        let url = serve().await;
        let cases: Vec<Case> = vec![
            ("pr-merged", vec![("pr", format!("{PR}/1"))], "held"),
            ("pr-merged", vec![("pr", format!("{PR}/2"))], "not-yet"),
            ("pr-merged", vec![("pr", format!("{PR}/3"))], "failed"),
            ("pr-merged", vec![("pr", format!("{PR}/404"))], "missing"),
            ("slot-ready", vec![("slot", "1".into())], "held"),
            ("slot-ready", vec![("slot", "3".into())], "not-yet"),
            ("slot-ready", vec![("slot", "2".into())], "failed"),
            ("slot-ready", vec![("slot", "9".into())], "missing"),
            ("ci-green-on-head", vec![("pr", format!("{PR}/4"))], "held"),
            (
                "ci-green-on-head",
                vec![("pr", format!("{PR}/2"))],
                "not-yet",
            ),
            (
                "ci-green-on-head",
                vec![("pr", format!("{PR}/5"))],
                "failed",
            ),
            (
                "ci-green-on-head",
                vec![("pr", format!("{PR}/404"))],
                "missing",
            ),
            (
                "release-tag-exists",
                vec![("repo", "o/r".into()), ("tag", "v1".into())],
                "held",
            ),
            (
                "release-tag-exists",
                vec![("repo", "o/r".into()), ("tag", "v2".into())],
                "not-yet",
            ),
            (
                "release-tag-exists",
                vec![("repo", "x/y".into()), ("tag", "v1".into())],
                "missing",
            ),
            (
                "credential-exists",
                vec![("scope", "ws".into()), ("name", "tok".into())],
                "held",
            ),
            (
                "credential-exists",
                vec![("scope", "ws".into()), ("name", "unset".into())],
                "not-yet",
            ),
            (
                "credential-exists",
                vec![("scope", "ws".into()), ("name", "nope".into())],
                "missing",
            ),
            (
                "node-version-at-least",
                vec![("node", "new".into()), ("version", "1.9.0".into())],
                "held",
            ),
            (
                "node-version-at-least",
                vec![("node", "old".into()), ("version", "1.9.0".into())],
                "not-yet",
            ),
            (
                "node-version-at-least",
                vec![("node", "off".into()), ("version", "1.9.0".into())],
                "not-yet",
            ),
            (
                "node-version-at-least",
                vec![("node", "ghost".into()), ("version", "1.9.0".into())],
                "missing",
            ),
            ("ticket-closed", vec![("ticket", "done-t".into())], "held"),
            (
                "ticket-closed",
                vec![("ticket", "open-t".into())],
                "not-yet",
            ),
            ("ticket-closed", vec![("ticket", "ghost".into())], "missing"),
            (
                "session-turn-started",
                vec![("session", "fresh".into())],
                "held",
            ),
            (
                "session-turn-started",
                vec![("session", "stale".into())],
                "not-yet",
            ),
            (
                "session-turn-started",
                vec![("session", "never".into())],
                "not-yet",
            ),
            (
                "session-turn-started",
                vec![("session", "ghost".into())],
                "missing",
            ),
        ];
        for (name, args, want) in cases {
            let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let ran = run(&url, name, &args).await;
            assert_eq!(kind(&ran), want, "{name} {args:?}: {ran:?}");
        }
    }

    #[tokio::test]
    async fn a_failed_check_names_the_checks_and_a_closed_pull_request_says_so() {
        let url = serve().await;
        let ran = run(&url, "ci-green-on-head", &[("pr", &format!("{PR}/5"))]).await;
        let ProbeRun::Failed(out) = ran else {
            panic!("{ran:?}")
        };
        assert!(out.contains("build, lint"), "{out}");
        let ran = run(&url, "pr-merged", &[("pr", &format!("{PR}/3"))]).await;
        let ProbeRun::Failed(out) = ran else {
            panic!("{ran:?}")
        };
        assert!(out.contains("without merging"), "{out}");
    }

    #[tokio::test]
    async fn a_wrong_token_is_broken_not_missing() {
        let url = serve().await;
        let args = BTreeMap::from([("ticket".to_owned(), "done-t".to_owned())]);
        let env = Env::for_tests().with("OVERLORD_URL", &url);
        let call = ConditionCall {
            key: KEY,
            token: "nope",
            args: &args,
            since: SINCE,
            timeout_s: 20,
        };
        let ran = run_condition(&env, tool("ticket-closed").unwrap().script, &call).await;
        assert!(
            matches!(&ran, ProbeRun::Broken(m) if m.contains("403")),
            "{ran:?}"
        );
        let call = ConditionCall {
            key: "other",
            token: TOKEN,
            args: &args,
            since: SINCE,
            timeout_s: 20,
        };
        let ran = run_condition(&env, tool("ticket-closed").unwrap().script, &call).await;
        assert!(
            matches!(&ran, ProbeRun::Broken(m) if m.contains("403")),
            "{ran:?}"
        );
    }

    #[tokio::test]
    async fn a_pull_request_url_reaches_the_api_encoded_and_intact() {
        let url = serve().await;
        // The pull request's URL is itself a query value: its `:` and `/` must be encoded for the API to find it.
        let ran = run(&url, "pr-merged", &[("pr", &format!("{PR}/1"))]).await;
        assert_eq!(kind(&ran), "held", "{ran:?}");
    }

    #[test]
    fn the_catalog_has_unique_names_params_and_a_shebang() {
        let mut names: Vec<_> = CATALOG.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CATALOG.len());
        for t in CATALOG {
            assert!(
                t.script.starts_with("#!/usr/bin/env python3\n"),
                "{}",
                t.name
            );
            assert!(
                !t.title.is_empty() && !t.description.is_empty() && !t.params.is_empty(),
                "{}",
                t.name
            );
            for p in t.params {
                let read = format!("ovl_arg(\"{p}\")");
                assert!(t.script.contains(&read), "{} never reads {read}", t.name);
            }
        }
        assert!(tool("pr-merged").is_some() && tool("nope").is_none());
    }
}
