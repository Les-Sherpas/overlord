//! An `overlord` verb run by overlordd: for a client (`POST /api/verb`, as the principal its token proved) and for
//! the user's signed-in session (a settings row whose editor is another verb, and the panel actions whose
//! Rust function lives behind its verb). Both go through the one dispatcher, [`Registry::run_as`](crate::cli::Registry::run_as).

use std::fmt;
use std::sync::Arc;

use overlord_core::{Env, Error, Exec, RealExec};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::approvals::Hand;
use crate::caller::Principal;
use crate::cli::{Inputs, Invocation};
use crate::rpc::backend::Backend;

/// Runs `overlord <argv>`.
pub trait Verbs: Send + Sync + fmt::Debug {
    /// The verb run for the user's session: its JSON answer (`Null` when it printed nothing, its text when it printed no
    /// JSON); a refusal in the verb's words; a crash as an internal error with its stderr.
    fn run(&self, argv: &[String]) -> Result<Value, Error>;

    /// [`Verbs::run`] for a caller that only holds a token (the bearer, a client token): a verb that acts for the user
    /// waits for the user's approval in the panel ([`crate::approvals`]) instead of running.
    fn run_from_token(&self, argv: &[String]) -> Result<Value, Error> {
        self.run(argv)
    }

    /// The verb run for `invocation`'s principal: what it printed and its exit code, as the CLI would.
    fn run_for(&self, argv: &[String], invocation: Invocation) -> Result<Ran, Error> {
        let _ = (argv, invocation);
        Err(Error::internal(
            "this verb runner runs the user's verbs only",
        ))
    }
}

/// What a verb printed and its exit code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// The verb registry in-process, against overlordd's environment (its state dir, its db), on a thread of its own:
/// an async verb builds its own runtime, which cannot nest in the API's.
#[derive(Clone)]
pub struct ChildVerbs {
    env: Env,
    exec: Arc<dyn Exec>,
    /// overlordd's session host, handed to every verb it runs.
    rpc: Arc<dyn Backend>,
}

impl fmt::Debug for ChildVerbs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildVerbs").finish_non_exhaustive()
    }
}

impl ChildVerbs {
    /// The registry over `env`, its programs run for real, its verbs acting on the sessions through `rpc`.
    pub fn of(env: &Env, rpc: Arc<dyn Backend>) -> ChildVerbs {
        ChildVerbs::with_exec(env, Arc::new(RealExec::new(env.clone())), rpc)
    }

    /// [`ChildVerbs::of`] with the programs its verbs start run through `exec`.
    pub fn with_exec(env: &Env, exec: Arc<dyn Exec>, rpc: Arc<dyn Backend>) -> ChildVerbs {
        ChildVerbs {
            env: env.clone(),
            exec,
            rpc,
        }
    }
}

/// What a refused verb prints on stdout: `{"error": …}` or `{"needs": …}`, the whole of it (the CLI pretty-prints its
/// JSON over several lines), else its last line (one compact JSON line after other output).
fn refusal_of(out: &str) -> Option<String> {
    let out = out.trim();
    [out, out.lines().last()?].into_iter().find_map(|text| {
        let value: Value = serde_json::from_str(text).ok()?;
        ["error", "needs"]
            .into_iter()
            .find_map(|k| value.get(k).and_then(Value::as_str).map(str::to_owned))
    })
}

/// A verb's exit code and output as its answer.
pub fn answer_of(argv: &[String], code: i32, out: &str, err: &str) -> Result<Value, Error> {
    if code == 0 {
        let text = out.trim();
        if text.is_empty() {
            return Ok(Value::Null);
        }
        return Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())));
    }
    if let Some(said) = refusal_of(out) {
        return Err(Error::refused_with(said, code));
    }
    let verb = format!(
        "overlord {}",
        argv.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
    );
    let said = err.trim();
    Err(Error::internal(if said.is_empty() {
        format!("{verb} exited {code} with nothing said")
    } else {
        said.to_owned()
    }))
}

impl Verbs for ChildVerbs {
    /// the user's session runs it as the user; overlordd never reads its own stdin, files or directory for it.
    fn run(&self, argv: &[String]) -> Result<Value, Error> {
        let user = Invocation {
            principal: Some(Principal::User),
            inputs: Inputs {
                remote: true,
                ..Inputs::default()
            },
            hand: Hand::Panel,
            ..Invocation::default()
        };
        let ran = self.run_for(argv, user)?;
        answer_of(argv, ran.code, &ran.stdout, &ran.stderr)
    }

    fn run_from_token(&self, argv: &[String]) -> Result<Value, Error> {
        let user = Invocation {
            principal: Some(Principal::User),
            inputs: Inputs {
                remote: true,
                ..Inputs::default()
            },
            hand: Hand::Token,
            ..Invocation::default()
        };
        let ran = self.run_for(argv, user)?;
        answer_of(argv, ran.code, &ran.stdout, &ran.stderr)
    }

    fn run_for(&self, argv: &[String], mut invocation: Invocation) -> Result<Ran, Error> {
        invocation.rpc = Some(Arc::clone(&self.rpc));
        // The API's blocking worker still has the daemon runtime context; the verb's new thread does not.
        invocation.daemon_runtime = tokio::runtime::Handle::try_current().ok();
        let (env, exec, owned) = (self.env.clone(), Arc::clone(&self.exec), argv.to_vec());
        std::thread::spawn(move || -> Result<Ran, Error> {
            let registry = crate::cli::registry(&env)?;
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = registry.run_as(&owned, &env, exec, invocation, &mut out, &mut err);
            Ok(Ran {
                code,
                stdout: String::from_utf8_lossy(&out).into_owned(),
                stderr: String::from_utf8_lossy(&err).into_owned(),
            })
        })
        .join()
        .map_err(|_| Error::internal("the verb's thread panicked"))?
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::answer_of;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// The CLI pretty-prints its refusal over several lines: the whole stdout is the JSON, its last line only `}`.
    #[test]
    fn a_refusal_printed_over_several_lines_is_read_whole() {
        let out = "{\n  \"error\": \"no session to keep in p1\"\n}\n";
        let err = answer_of(&argv(&["session", "set-model"]), 1, out, "").unwrap_err();
        assert_eq!(err.message(), "no session to keep in p1");
    }

    /// One compact refusal line after other output still reads as the refusal.
    #[test]
    fn a_refusal_on_the_last_line_after_other_output_is_read() {
        let out = "working…\n{\"needs\": \"a reason\"}\n";
        let err = answer_of(&argv(&["scout", "spawn"]), 1, out, "").unwrap_err();
        assert_eq!(err.message(), "a reason");
    }
}
