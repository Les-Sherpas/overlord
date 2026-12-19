//! `overlord lavish`: its words, and that it is nothing the verb tree, the MCP tools or the guard know.

use crate::tests::verb_support::run_client;

use crate::cli::access::access_of;
use crate::cli::lavish::{Invocation, parse};
use crate::cli::tools::{Role, tool_for};
use crate::lavish::wrapper::Refusal;
use overlord_core::Env;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

#[test]
fn the_words_are_the_helpers_and_publishing_or_ending_is_sent_to_the_artifact_verbs() {
    assert_eq!(
        parse(&words(&["playbook", "input"])),
        Ok(Invocation::Guidance {
            args: words(&["playbook", "input"])
        })
    );
    assert_eq!(
        parse(&words(&["--help"])),
        Ok(Invocation::Help { command: None })
    );
    for old in [
        &["a.html"][..],
        &["a.html", "--no-open"],
        &["end", "a.html"],
    ] {
        assert_eq!(
            parse(&words(old)),
            Ok(Invocation::Refused(Refusal::Publish)),
            "{old:?}"
        );
    }
    assert!(parse(&[]).is_err());
}

#[test]
fn it_is_no_verb_no_tool_and_nothing_the_guard_refuses() {
    assert_eq!(access_of("lavish"), None);
    for role in Role::ALL {
        assert_eq!(tool_for(role, &words(&["lavish"])), None);
    }
}

#[test]
fn the_client_runs_it_before_the_verb_registry_and_a_usage_error_needs_no_overlordd() {
    let ran = run_client(&Env::empty(), &["lavish"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.stderr.contains("usage: overlord lavish design"),
        "{}",
        ran.stderr
    );
}
