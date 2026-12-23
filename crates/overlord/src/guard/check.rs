//! The guard's check of one tool call (`overlord guard check`, `overlord guard launches`, and the agent's hook): the
//! request and reply of layer 09 Decision 2, and the session state the caller chains between calls (Decision 4). The
//! state holds what the guard hook's process keeps in memory: the shell's definitions, the resolved role, the rc
//! snapshot and the last checker failure. A state this build cannot read starts a fresh session.
//!
//! Each call splits the state into three cells, because `check_bash` holds the definitions mutably while the probe
//! and the lazy role read the other two.

use std::cell::RefCell;

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::guard::builds::launches as builds_launch;
use overlord_core::guard::{Defs, Hit, Probe as _, ProbeError, Rule, Standing, Who};
use overlord_core::redact::redact;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::host::HostProbe;
use super::rule_grants::OncePass;
use super::session::{Guard, Identity, identity, reason};

/// The standing resolved once for a session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StandingMemo {
    pub standing: Option<Standing>,
}

/// The rc snapshot and the stamp of the files it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RcSnapshot {
    pub stamp: String,
    pub defs: Defs,
}

/// What a session carries between two guard calls (layer 09 Decision 4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub defs: Defs,
    pub standing: Option<StandingMemo>,
    pub rc: Option<RcSnapshot>,
    /// The last checker failure whose warning was shown; a passing check clears it.
    pub failing: String,
}

/// The state split into the cells one call uses.
struct Cells {
    defs: RefCell<Defs>,
    standing: RefCell<Option<StandingMemo>>,
    rc: RefCell<Option<RcSnapshot>>,
    failing: String,
}

impl Cells {
    fn of(state: SessionState) -> Cells {
        Cells {
            defs: RefCell::new(state.defs),
            standing: RefCell::new(state.standing),
            rc: RefCell::new(state.rc),
            failing: state.failing,
        }
    }

    fn state(self, failing: String) -> SessionState {
        SessionState {
            defs: self.defs.into_inner(),
            standing: self.standing.into_inner(),
            rc: self.rc.into_inner(),
            failing,
        }
    }
}

/// The state a request carries, or a fresh one when it carries none this build reads.
fn state_of(request: &Value) -> SessionState {
    request
        .get("state")
        .filter(|s| !s.is_null())
        .and_then(|s| serde_json::from_value(s.clone()).ok())
        .unwrap_or_default()
}

/// A request's string field, refused when absent or not a string.
fn text_field<'a>(request: &'a Value, verb: &str, name: &str) -> Result<&'a str, Error> {
    request.get(name).and_then(Value::as_str).ok_or_else(|| {
        Error::refused(format!(
            "{verb}: stdin is not a request: `{name}` is not a string"
        ))
    })
}

/// The guard's answer on one tool call (`overlord guard check`), from overlordd's facts as they are now.
pub fn check(request: &Value, env: &Env, exec: &dyn Exec) -> Result<Value, Error> {
    super::facts::forget();
    let Some(id) = identity(env) else {
        return Ok(json!({"block": false, "reason": null, "notify": null, "state": null}));
    };
    let tool = text_field(request, "guard check", "tool")?;
    let cwd = text_field(request, "guard check", "cwd")?;
    let input = request.get("input").cloned().unwrap_or(Value::Null);
    let state = state_of(request);
    let cells = Cells::of(state);
    let rc = &cells.rc;
    let probe = HostProbe::new(env, exec, id.key.as_deref(), rc);
    let guard = Guard::new(&id, env, exec, &probe, &cells.defs, &cells.standing);
    let (verdict, passed) = with_once_passes(
        &|| probe.once_passes(),
        &|rule| probe.pass_once(rule),
        || guard.check(tool, &input, cwd),
    );
    if matches!(verdict, Ok(None))
        && let Some(key) = id.key.as_deref()
    {
        spend_once_passes(env, key, &passed);
    }
    match verdict {
        Ok(Some(hit)) => {
            let text = reason(&hit, guard.standing().as_ref());
            let warning = probe.take_scan_warning();
            let reply = block_reply(&hit, &text, cells.state(String::new()));
            Ok(with_scan_warning(reply, warning))
        }
        Ok(None) => {
            let warning = probe.take_scan_warning();
            let standing = guard.standing();
            if let Some(why) = warning.as_deref()
                && !standing.as_ref().is_some_and(|s| s.main)
                && probe.rule_applies(Rule::GuardUnavailable)
            {
                let hit = Hit {
                    rule: Rule::GuardUnavailable,
                    matched: format!(
                        "the secret scan of this commit or push could not run ({why}); only a `git commit` or `git push` waits for it"
                    ),
                    in_text: false,
                };
                let reply = block_reply(
                    &hit,
                    &reason(&hit, standing.as_ref()),
                    cells.state(String::new()),
                );
                return Ok(with_scan_warning(reply, warning));
            }
            let reply = pass_reply(cells.state(String::new()));
            Ok(with_scan_warning(reply, warning))
        }
        Err(ProbeError(msg)) => {
            let notify = (msg != cells.failing).then(|| {
                format!("overlord-merge-guard: checker failed ({msg}); plain-text check only")
            });
            let failing = msg.clone();
            let standing = guard.standing();
            let hit = guard.fallback_launch_store(tool, &input, cwd).or_else(|| {
                Guard::fallback(tool, &input, standing.as_ref())
                    .filter(|hit| probe.rule_applies(hit.rule))
            });
            let state = cells.state(failing);
            let mut out = match hit {
                Some(hit)
                    if private_launch_store(&hit)
                        && matches!(tool, "bash" | "run_process" | "eval") =>
                {
                    block_reply(
                        &hit,
                        super::session::LAUNCH_STORE_CHECKER_UNAVAILABLE,
                        state,
                    )
                }
                Some(hit) => block_reply(&hit, &reason(&hit, standing.as_ref()), state),
                None => pass_reply(state),
            };
            if let Some(object) = out.as_object_mut() {
                object.insert("notify".to_owned(), notify.map_or(Value::Null, Value::from));
            }
            Ok(out)
        }
    }
}

/// `check`'s verdict once the session's `once` passes had their say: a refusal whose rule and call (as its card shows
/// it) a pass names is checked again with that rule skipped, so the call runs past it while every other rule still
/// applies. Answers the verdict and the passes it used, each spent only once the call passes.
fn with_once_passes(
    passes: &dyn Fn() -> Vec<OncePass>,
    pass_once: &dyn Fn(Rule),
    check: impl Fn() -> Result<Option<Hit>, ProbeError>,
) -> (Result<Option<Hit>, ProbeError>, Vec<OncePass>) {
    let mut verdict = check();
    let mut used: Vec<OncePass> = Vec::new();
    while let Ok(Some(hit)) = &verdict {
        if private_launch_store(hit) {
            break;
        }
        let call = redact(&hit.matched);
        let rule = hit.rule;
        let fits = |p: &OncePass| p.rule == rule.as_str() && p.call == call;
        if used.iter().any(|p| p.rule == rule.as_str()) {
            break;
        }
        let Some(pass) = passes().into_iter().find(fits) else {
            break;
        };
        pass_once(rule);
        used.push(pass);
        verdict = check();
    }
    (verdict, used)
}

/// The private restore file is not inspectable under either a lasting or a one-call host reach grant.
fn private_launch_store(hit: &Hit) -> bool {
    hit.rule == Rule::SessionHostReach && hit.matched == overlord_core::state::SESSION_HOST_STORE
}

/// Spend the `once` passes a call that passed used, through overlordd (`overlord guard grant-spend`), which proves the
/// session. One that cannot be spent stays: the user can still revoke it from the card.
fn spend_once_passes(env: &Env, key: &str, used: &[OncePass]) {
    for pass in used {
        let argv: Vec<String> = [
            "guard",
            "grant-spend",
            "--project",
            key,
            "--rule",
            &pass.rule,
            "--call",
            &pass.call,
        ]
        .map(str::to_owned)
        .to_vec();
        let _ = crate::client::run_remote(env, &argv, super::PROBE_TIMEOUT);
    }
}

/// `reply` with the warning a secret scan that could not run leaves: the command was let through unscanned.
fn with_scan_warning(mut reply: Value, warning: Option<String>) -> Value {
    if let (Some(why), Some(object)) = (warning, reply.as_object_mut()) {
        object.insert(
            "notify".to_owned(),
            Value::from(format!(
                "overlord-merge-guard: secret scan unavailable ({why}); the commit or push was not scanned"
            )),
        );
    }
    reply
}

/// A refusal: `rule` and `call` (the refused call, redacted) are what the guard extension records as the session's
/// blocked-rule card (`overlord subject block-rule`).
fn block_reply(hit: &Hit, text: &str, state: SessionState) -> Value {
    json!({
        "block": true,
        "reason": text,
        "rule": hit.rule.as_str(),
        "call": redact(&hit.matched),
        "notify": null,
        "state": state_value(state),
    })
}

fn pass_reply(state: SessionState) -> Value {
    json!({"block": false, "reason": null, "notify": null, "state": state_value(state)})
}

fn state_value(state: SessionState) -> Value {
    serde_json::to_value(state).unwrap_or(Value::Null)
}

/// Whether `command` starts a build, a test or a dev server (`overlord guard launches`, for overlord-processes): the
/// checker's build detector, with the session's rc definitions. No rules run, and nothing is recorded: a protected
/// push it reads spends no `ask-every-time` yes (`guard check` does, once).
pub fn launches(request: &Value, env: &Env, exec: &dyn Exec) -> Result<Value, Error> {
    let Some(Identity {
        session,
        standing,
        key,
    }) = identity(env)
    else {
        return Ok(json!({"launches": false, "state": null}));
    };
    let command = text_field(request, "guard launches", "command")?;
    let cwd = text_field(request, "guard launches", "cwd")?;
    let state = state_of(request);
    let cells = Cells::of(state);
    let probe = HostProbe::new(env, exec, key.as_deref(), &cells.rc);
    // The rc definitions the probe loads; a probe that fails starts from none: a launch check never fails on it.
    let mut defs = probe.shell_defs().unwrap_or_else(|_| Defs::empty());
    let who = Who::new(session.as_deref(), standing);
    let launched = builds_launch(command, cwd, &probe, &mut defs, &who);
    let failing = cells.failing.clone();
    Ok(json!({"launches": launched, "state": state_value(cells.state(failing))}))
}

/// The request's JSON object (`guard check` and `guard launches` read stdin as one).
pub fn request_of(verb: &str, text: &str) -> Result<Map<String, Value>, Error> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(other) => Err(Error::refused(format!(
            "{verb}: stdin is not a request: expected an object, got {}",
            kind_of(&other)
        ))),
        Err(e) => Err(Error::refused(format!(
            "{verb}: stdin is not a request: {e}"
        ))),
    }
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
#[allow(
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_value,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_its_rule_and_the_refused_call_for_the_blocked_rule_card() {
        let hit = Hit {
            rule: Rule::GhPrMerge,
            matched: "gh pr merge 5".to_owned(),
            in_text: false,
        };
        let reply = block_reply(&hit, "refused", SessionState::default());
        assert_eq!(reply["block"], json!(true));
        assert_eq!(reply["rule"], json!("gh-pr-merge"));
        assert_eq!(reply["call"], json!("gh pr merge 5"));
        assert_eq!(reply["reason"], json!("refused"));
        let pass = pass_reply(SessionState::default());
        assert!(pass.get("rule").is_none() && pass.get("call").is_none());
    }

    /// A checker that refuses `./run.sh` under `opaque-script`, then `pkill node` under `kill-pattern`, each only while
    /// its rule was not passed.
    fn checker(passed: &RefCell<Vec<Rule>>, command: &str) -> Result<Option<Hit>, ProbeError> {
        let refuse = |rule: Rule, matched: &str| {
            (!passed.borrow().contains(&rule)).then(|| Hit {
                rule,
                matched: matched.to_owned(),
                in_text: false,
            })
        };
        Ok(command
            .contains("./run.sh")
            .then(|| refuse(Rule::OpaqueScript, "./run.sh"))
            .flatten()
            .or_else(|| {
                command
                    .contains("pkill")
                    .then(|| refuse(Rule::KillPattern, "pkill node"))
                    .flatten()
            }))
    }

    fn once(rule: &str, call: &str) -> OncePass {
        OncePass {
            rule: rule.to_owned(),
            call: call.to_owned(),
        }
    }

    fn run(command: &str, passes: Vec<OncePass>) -> (Option<Rule>, Vec<OncePass>) {
        let skipped = RefCell::new(Vec::new());
        let (verdict, used) = with_once_passes(
            &|| passes.clone(),
            &|rule| skipped.borrow_mut().push(rule),
            || checker(&skipped, command),
        );
        (verdict.unwrap().map(|hit| hit.rule), used)
    }

    #[test]
    fn a_once_pass_lets_its_exact_call_past_its_rule_alone() {
        let pass = once("opaque-script", "./run.sh");
        assert_eq!(
            run("./run.sh", vec![pass.clone()]),
            (None, vec![pass.clone()])
        );
        assert_eq!(
            run("./run.sh && pkill node", vec![pass]),
            (
                Some(Rule::KillPattern),
                vec![once("opaque-script", "./run.sh")]
            )
        );
    }

    #[test]
    fn a_once_pass_for_another_call_or_rule_lets_nothing_through() {
        assert_eq!(
            run("./run.sh", vec![once("opaque-script", "./other.sh")]),
            (Some(Rule::OpaqueScript), Vec::new())
        );
        assert_eq!(
            run("./run.sh", vec![once("kill-pattern", "./run.sh")]),
            (Some(Rule::OpaqueScript), Vec::new())
        );
        assert_eq!(
            run("./run.sh", Vec::new()),
            (Some(Rule::OpaqueScript), Vec::new())
        );
    }
}
