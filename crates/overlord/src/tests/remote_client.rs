//! The acceptance of the remote client: `overlord` runs as an overlordd client (`client::run`) from a root whose
//! environment names no state dir and whose own default state dir (`$HOME/.local/state/overlord`) is mode 000. Every
//! leaf that is not `local` builds and sends its request to overlordd without opening any state.

use crate::tests::verb_support;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::cli::access::{Access, access_of, client_inputs};
use overlord_core::Env;
use overlord_core::cli::argv::{OptKind, flag_of};
use overlord_core::cli::{Command as Node, Group};
use overlord_core::http::HttpRoute;
use overlord_core::state::STATE_TAIL;
use overlord_testkit::{fake_origin, json_reply};
use serde_json::Value;
use verb_support::run_client;

/// The client's root: a home whose default state dir no process of this user can open.
struct ClientRoot {
    dir: tempfile::TempDir,
}

impl ClientRoot {
    fn new() -> ClientRoot {
        let dir = tempfile::Builder::new()
            .prefix("overlord-client-")
            .tempdir()
            .unwrap();
        let state = dir.path().join("home").join(STATE_TAIL);
        std::fs::create_dir_all(&state).unwrap();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o000)).unwrap();
        ClientRoot { dir }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// The client's default state dir, still empty and still mode 000.
    fn assert_untouched(&self) {
        let state = self.home().join(STATE_TAIL);
        let mode = std::fs::metadata(&state).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o000);
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
        let left: Vec<_> = std::fs::read_dir(&state).unwrap().collect();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(left.is_empty(), "the client wrote {left:?}");
    }

    /// The client's environment from this root against `url` with `token`: nothing of the server's.
    fn env(&self, url: &str, token: &str) -> Env {
        Env::empty()
            .with("HOME", self.home().to_string_lossy())
            .with("PATH", "/usr/bin:/bin")
            .with("LC_ALL", "C")
            .with("OVERLORD_URL", url)
            .with("OVERLORD_TOKEN", token)
    }
}

impl Drop for ClientRoot {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(
            self.home().join(STATE_TAIL),
            std::fs::Permissions::from_mode(0o700),
        );
    }
}

/// An overlordd that answers every verb `{}` and records the argv it was asked.
struct Recorder {
    url: String,
    route: HttpRoute,
    asked: Arc<Mutex<Vec<Vec<String>>>>,
}

impl Recorder {
    fn start() -> Recorder {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let route = HttpRoute::from_fn(move |request| {
            if let Ok(body) = serde_json::from_slice::<Value>(request.body()) {
                let argv = body["argv"].as_array().map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                });
                record.lock().unwrap().push(argv);
            }
            let answer = serde_json::json!({ "code": 0, "stdout": "{}\n", "stderr": "" });
            json_reply(200, &[], answer.to_string().into_bytes())
        });
        Recorder {
            url: fake_origin(),
            route,
            asked,
        }
    }
}

/// Each leaf under `group`, hidden ones included: its path and the argv that fills its required options.
fn leaves(
    group: &Group<crate::cli::Verb>,
    prefix: &[String],
    out: &mut Vec<(String, Vec<String>)>,
) {
    for entry in &group.commands {
        let mut path = prefix.to_vec();
        path.push(entry.name.clone());
        match &entry.command {
            Node::Group(inner) => leaves(inner, &path, out),
            Node::Leaf(leaf) => {
                let shown = path.join(" ");
                let files = client_inputs(&shown).files;
                let mut argv = path.clone();
                for opt in &leaf.opts {
                    let value = |choices: &Option<Vec<String>>| {
                        if files.contains(&opt.key.as_str()) {
                            return "-".to_owned();
                        }
                        choices
                            .as_ref()
                            .and_then(|c| c.first().cloned())
                            .unwrap_or_else(|| "x".to_owned())
                    };
                    match &opt.kind {
                        OptKind::String {
                            required: true,
                            choices,
                            ..
                        }
                        | OptKind::Strings {
                            required: true,
                            choices,
                        } => argv.extend([flag_of(opt), value(choices)]),
                        OptKind::Int { required: true, .. } => {
                            argv.extend([flag_of(opt), "1".to_owned()]);
                        }
                        OptKind::Positional {
                            optional: false,
                            choices,
                            ..
                        } => argv.push(value(choices)),
                        _ => {}
                    }
                }
                out.push((shown, argv));
            }
        }
    }
}

#[test]
fn every_leaf_that_is_not_local_reaches_overlordd_without_opening_any_state() {
    let registry = crate::cli::registry(&overlord_core::Env::empty()).unwrap();
    let mut all = Vec::new();
    leaves(registry.root(), &[], &mut all);
    let remote: Vec<_> = all
        .into_iter()
        .filter(|(path, _)| {
            access_of(path)
                .is_some_and(|access| !matches!(access, Access::Local | Access::LocalOrTool))
        })
        .collect();
    assert!(remote.len() > 100, "{} leaves", remote.len());
    let recorder = Recorder::start();
    let client = ClientRoot::new();
    let mut reached = BTreeSet::new();
    for (path, argv) in &remote {
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        let env = client
            .env(&recorder.url, "ovl_l_test")
            .with_http_route(&recorder.url, recorder.route.clone());
        let out = run_client(&env, &args);
        let said = format!("{}{}", out.stdout, out.stderr);
        assert_eq!(
            out.code,
            0,
            "`overlord {}` did not reach overlordd: {said}",
            args.join(" ")
        );
        reached.insert(path.clone());
    }
    let asked: BTreeSet<String> = recorder
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|argv| first_path(argv, &remote))
        .collect();
    assert_eq!(asked, reached);
    client.assert_untouched();
}

/// The leaf path an argv names: the longest of `remote`'s paths it starts with.
fn first_path(argv: &[String], remote: &[(String, Vec<String>)]) -> String {
    remote
        .iter()
        .map(|(path, _)| path)
        .filter(|path| {
            let words: Vec<&str> = path.split(' ').collect();
            argv.len() >= words.len() && argv.iter().zip(&words).all(|(a, w)| a == w)
        })
        .max_by_key(|path| path.len())
        .cloned()
        .unwrap_or_default()
}
