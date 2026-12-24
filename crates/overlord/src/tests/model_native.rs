//! Synthetic answers at the OMP executable boundary; production model selection, framing and consumers run unchanged.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::state::iso_millis;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;

use crate::config::settings::{Writer, plan_set_with_model_choice, set_setting, unset_setting};
use crate::config::stored::{
    FALLBACK_DEFAULT, FALLBACK_SETTING, FOOTPRINT_MODEL, MEMORY_API_MODEL, MEMORY_EMBEDDER,
    SCHEDULES_MODEL, TITLES_MODEL, stored_model_choice,
};
use crate::cron::explain::explain;
use crate::footprint::analyse::{AnalyseDeps, analyse};
use crate::footprint::store::ranked_of;
use crate::memory::embed::embedder_for;
use crate::model::{Omp, OneShot};
use crate::rpc::fake::FakeHost;
use crate::session_files::session::SessionModel;
use crate::session_host::RpcHost;
use crate::store::overrides::{ModelOverride, move_under_override, override_of};
use crate::store::sessions::{RecordedModel, move_home, read_session, write_model};
use crate::swarm::fallback::{
    FallbackEpisodes, FallbackOps, SwarmFallback, fallback_idle, fallback_model,
};
use crate::vigie::inference;

use super::api_support::{Fixture, KEY, T0, app, post, running};

const MODEL: &str = "openai-codex/gpt-6.1-terra";
const HIGH: &str = "openai-codex/gpt-6.1-terra:high";

fn fake_omp(env: &Env, root: &Path) -> Env {
    let executable = root.join("inference-test-omp");
    std::fs::write(
        &executable,
        r#"#!/bin/sh
set -eu
[ "$#" = 3 ] && [ "$1" = auth-gateway ] && [ "$2" = stdio ] && [ "$3" = --exact-model ] || exit 3
[ -n "$PI_CODING_AGENT_DIR" ] && [ -z "${OMP_AUTH_ENCRYPT+x}" ] || exit 4
IFS= read -r frame
printf '%s\n' "$frame" > "$TEST_INFERENCE_DIR/frame.json"
printf '%s\n' '{"ready":true}'
exec /bin/cat "$TEST_INFERENCE_DIR/reply.json"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    env.clone()
        .with("OVERLORD_OMP", executable.to_string_lossy())
        .with("TEST_INFERENCE_DIR", root.to_string_lossy())
}

fn reply(root: &Path, status: u16, body: &Value) {
    std::fs::write(
        root.join("reply.json"),
        json!({"id": 1, "status": status, "body": body}).to_string(),
    )
    .unwrap();
}

fn answer(root: &Path, text: &str) {
    reply(
        root,
        200,
        &json!({"model": MODEL, "status": "completed", "output": [
            {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": text}]}
        ]}),
    );
}

fn frame(root: &Path) -> Value {
    let bytes = std::fs::read(root.join("frame.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn assert_native_text_call(root: &Path, marker: &str) {
    let request = frame(root);
    assert_eq!(request["path"], "/v1/responses");
    let body = &request["body"];
    assert_eq!(body["model"], HIGH);
    assert!(body["input"].as_str().unwrap().contains(marker));
    assert!(body.get("tools").is_none());
}

#[tokio::test]
async fn native_background_models_use_the_stored_provider_and_effort() {
    let mut f = Fixture::new();
    let root = f.world.root().to_path_buf();
    f.env = fake_omp(&f.env, &root);
    let db = f.open_db();
    for id in [TITLES_MODEL, SCHEDULES_MODEL, FOOTPRINT_MODEL] {
        let saved = set_setting(&db, &f.env, KEY, id, HIGH, T0, &Writer::default()).unwrap();
        assert_eq!(saved.value.as_deref(), Some(HIGH));
    }

    let file = root.join("navigator.jsonl");
    std::fs::write(&file, concat!(r#"{"id":"1","message":{"content":"Plan the synthetic picnic","role":"user","timestamp":1},"type":"message"}"#, "\n")).unwrap();
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Ann".to_owned(), Some(running(&file.to_string_lossy())));
    answer(&root, r#"{"1":"Picnic plan"}"#);
    let deps = f.deps();
    let titler = Arc::clone(&deps.seams.titles.titler);
    let router = app(deps);
    let body = json!({"items": [{"key": "user:1", "role": "user"}]});
    let requested = post(&router, "/api/sessions/Ann/titles", &body).await;
    assert_eq!(requested.status, StatusCode::OK, "{}", requested.text);
    assert_eq!(requested.json()["pending"], 1);
    let titler = titler.get().unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !titler.idle() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let navigator = post(&router, "/api/sessions/Ann/titles", &body)
        .await
        .json();
    assert_eq!(navigator["titles"][0]["title"], "Picnic plan");
    assert_native_text_call(&root, "Plan the synthetic picnic");

    let db = Arc::new(Mutex::new(db));
    answer(&root, r#"{"cron":"0 9 * * 1-5"}"#);
    let cron = explain(&db, KEY, "Every weekday at 9", &Omp, &f.env, T0)
        .await
        .unwrap();
    assert_eq!(cron.schedule, "0 9 * * 1-5");
    assert_native_text_call(&root, "Every weekday at 9");

    let make = "build:\n\techo synthetic\n";
    let exec = FakeExec::new()
        .on(
            "rev-parse --verify --quiet refs/remotes/origin/HEAD",
            Ran::code(1),
        )
        .on("rev-parse --verify --quiet HEAD^{tree}", Ran::ok("tree"))
        .on(
            "ls-tree",
            Ran::ok(format!("100644 blob b1 {}\tMakefile\n", make.len())),
        )
        .on(
            "cat-file --batch",
            Ran::default().with_raw(format!("b1 blob {}\n{make}\n", make.len())),
        );
    answer(&root, "Makefile\tbuild\tHEAVY\tfull build");
    let repo = "/synthetic/repo";
    analyse(
        &db,
        KEY,
        repo,
        &AnalyseDeps {
            model: Arc::new(Omp),
            exec: Arc::new(exec),
            env: f.env.clone(),
            now: Arc::new(|| T0),
        },
    )
    .await
    .unwrap();
    let ranks = ranked_of(&db.lock().unwrap(), repo).unwrap();
    assert_eq!(ranks[0].name, "build");
    assert_eq!(ranks[0].why, "full build");
    assert_native_text_call(&root, "echo synthetic");
}

#[tokio::test]
async fn the_native_fallback_pass_keeps_effort_without_replacing_the_sessions_own_model() {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("fallback-models.json");
    std::fs::write(
        &catalog,
        json!({"efforts": {
            "openai-codex/gpt-6.1-terra": ["high"],
            "openrouter/other/base": ["high"],
            "openrouter/other/base:high": []
        }})
        .to_string(),
    )
    .unwrap();
    f.env = f
        .env
        .with("OVERLORD_MODEL_CATALOG", catalog.to_string_lossy());
    let host = FakeHost::new();
    host.rpc().child("p1");
    let db = f.open_db();
    write_model(&db, KEY, "Ann", Some("openrouter/other/base"), Some("high")).unwrap();
    set_setting(
        &db,
        &f.env,
        KEY,
        FALLBACK_SETTING,
        HIGH,
        T0,
        &Writer::default(),
    )
    .unwrap();

    let mut swarm = f.swarm(T0);
    swarm.host = Arc::new(RpcHost::new(Arc::new(host.clone()), Arc::clone(&swarm.db)));
    let fallback = SwarmFallback { swarm: &swarm };
    let stored = fallback_model(&db, KEY).unwrap().unwrap();
    let choice = fallback
        .resolve(&stored.value, stored.choice)
        .await
        .unwrap();
    assert_eq!(choice.model, MODEL);
    fallback
        .move_to(KEY, "Ann", (&choice).into())
        .await
        .unwrap();
    assert!(
        host.rpc()
            .calls
            .contains(&format!("setModel p1 {MODEL} high"))
    );
    fallback
        .move_to(
            KEY,
            "Ann",
            RecordedModel::Exact {
                model: "openrouter/other/base",
                effort: Some("high"),
            },
        )
        .await
        .unwrap();
    assert!(
        host.rpc()
            .calls
            .contains(&"setModel p1 openrouter/other/base high".to_owned())
    );
    let row = read_session(&db, KEY, "Ann").unwrap().unwrap();
    assert_eq!(row.model.as_deref(), Some("openrouter/other/base"));
    assert_eq!(row.model_effort.as_deref(), Some("high"));
}

#[tokio::test]
async fn an_unresolved_legacy_fallback_return_requires_a_live_exact_pair() {
    const OWN: &str = "openrouter/live-model";
    const LEGACY: &str = "old-bare-selector";

    for (inherited, live) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut f = Fixture::new();
        let catalog = f.world.root().join("fallback-picker.json");
        std::fs::write(
            &catalog,
            json!({ "efforts": { (MODEL): ["high"], (OWN): ["low"] } }).to_string(),
        )
        .unwrap();
        f.env = f
            .env
            .with(crate::catalog::CATALOG_ENV, catalog.to_string_lossy());
        let db = f.open_db();
        move_home(&db, KEY, "Ann", "p1", "p1").unwrap();
        set_setting(
            &db,
            &f.env,
            KEY,
            FALLBACK_SETTING,
            HIGH,
            T0,
            &Writer::default(),
        )
        .unwrap();
        if inherited {
            crate::role_models::write_role_model(
                &db,
                KEY,
                crate::profile::Profile::Lead,
                &crate::role_models::RoleModel {
                    model: Some(LEGACY.to_owned()),
                    effort: None,
                },
                T0,
            )
            .unwrap();
        } else {
            crate::store::sessions::set_model(&db, KEY, "Ann", Some(LEGACY)).unwrap();
        }
        let file = f.world.root().join("legacy-fallback.jsonl");
        let turn = |stop_reason, at| {
            let entry = json!({
                "type": "message",
                "timestamp": iso_millis(at).unwrap(),
                "message": {
                    "role": "assistant", "provider": "openrouter", "model": "live-model",
                    "stopReason": stop_reason, "errorMessage": "service unavailable"
                }
            });
            std::fs::write(&file, format!("{entry}\n")).unwrap();
        };
        turn("error", T0);
        let host = FakeHost::new();
        {
            let mut rpc = host.rpc();
            let child = rpc.child("p1");
            child.session = Some(file.to_str().unwrap().to_owned());
            child.model = live.then(|| OWN.to_owned());
            child.thinking = live.then(|| "low".to_owned());
        }
        let mut swarm = f.swarm(T0);
        swarm.host = Arc::new(RpcHost::new(Arc::new(host.clone()), Arc::clone(&swarm.db)));
        let fallback = SwarmFallback { swarm: &swarm };
        let mut episodes = FallbackEpisodes::default();

        let moved = fallback_idle(
            &swarm.db,
            &swarm.env,
            KEY,
            T0,
            swarm.notify.as_ref(),
            &fallback,
            &mut episodes,
        )
        .await
        .unwrap();
        if live {
            assert_eq!(moved.moved, ["Ann"]);
            let over = override_of(&db, KEY, "Ann").unwrap().unwrap();
            assert_eq!(over.back, OWN);
            assert_eq!(over.back_effort.as_deref(), Some("low"));
            assert!(over.back_exact);

            turn("stop", T0 + 1.0);
            fallback_idle(
                &swarm.db,
                &swarm.env,
                KEY,
                T0 + 1.0,
                swarm.notify.as_ref(),
                &fallback,
                &mut episodes,
            )
            .await
            .unwrap();
            let rpc = host.rpc();
            assert_eq!(rpc.sessions["p1"].model.as_deref(), Some(OWN));
            assert_eq!(rpc.sessions["p1"].thinking.as_deref(), Some("low"));
        } else {
            assert!(moved.moved.is_empty(), "inherited: {inherited}");
            assert!(
                !host
                    .rpc()
                    .calls
                    .iter()
                    .any(|call| call.starts_with("setModel ")),
                "inherited: {inherited}"
            );
        }
        assert!(override_of(&db, KEY, "Ann").unwrap().is_none());
        let row = read_session(&db, KEY, "Ann").unwrap().unwrap();
        assert_eq!(row.model.as_deref(), (!inherited).then_some(LEGACY));
    }
}

#[tokio::test]
async fn a_saved_fallback_pair_survives_a_literal_selector_collision() {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("fallback-picker.json");
    let list = |efforts| {
        std::fs::write(&catalog, json!({ "efforts": efforts }).to_string()).unwrap();
    };
    list(json!({ (MODEL): ["high"] }));
    f.env = f
        .env
        .with(crate::catalog::CATALOG_ENV, catalog.to_string_lossy());
    let writer = Writer::default();
    let chosen = crate::swarm::models::check_launch_selector(&f.env, HIGH)
        .await
        .unwrap();
    plan_set_with_model_choice(
        &f.open_db(),
        &f.env,
        KEY,
        FALLBACK_SETTING,
        (HIGH, Some(&chosen)),
        T0,
        &writer,
    )
    .unwrap();

    // A fresh picker now lists a literal ID with exactly the same selector label.
    list(json!({ (MODEL): ["high"], (HIGH): [] }));
    let db = f.open_db();
    assert_eq!(fallback_model(&db, KEY).unwrap().unwrap().value, HIGH);
    move_home(&db, KEY, "Ann", "p1", "p1").unwrap();
    write_model(&db, KEY, "Ann", Some(HIGH), None).unwrap();
    let file = f.world.root().join("literal-fallback.jsonl");
    let turn = |stop_reason, at| {
        let entry = json!({
            "type": "message",
            "timestamp": iso_millis(at).unwrap(),
            "message": {
                "role": "assistant", "provider": "openai-codex", "model": "gpt-6.1-terra:high",
                "stopReason": stop_reason, "errorMessage": "service unavailable"
            }
        });
        std::fs::write(&file, format!("{entry}\n")).unwrap();
    };
    turn("error", T0);
    let host = FakeHost::new();
    host.rpc().child("p1").session = Some(file.to_str().unwrap().to_owned());
    let mut swarm = f.swarm(T0);
    swarm.host = Arc::new(RpcHost::new(Arc::new(host.clone()), Arc::clone(&swarm.db)));
    let fallback = SwarmFallback { swarm: &swarm };
    let mut episodes = FallbackEpisodes::default();

    let moved = fallback_idle(
        &swarm.db,
        &swarm.env,
        KEY,
        T0,
        swarm.notify.as_ref(),
        &fallback,
        &mut episodes,
    )
    .await
    .unwrap();
    assert_eq!(moved.moved, ["Ann"]);
    {
        let rpc = host.rpc();
        let live = &rpc.sessions["p1"];
        assert_eq!(live.model.as_deref(), Some(MODEL));
        assert_eq!(live.thinking.as_deref(), Some("high"));
    }

    // The automatic return must not rewrite the exact original row just because its ID equals the fallback label.
    turn("stop", T0 + 1.0);
    fallback_idle(
        &swarm.db,
        &swarm.env,
        KEY,
        T0 + 1.0,
        swarm.notify.as_ref(),
        &fallback,
        &mut episodes,
    )
    .await
    .unwrap();
    assert_eq!(host.rpc().sessions["p1"].model.as_deref(), Some(HIGH));
    let row = read_session(&db, KEY, "Ann").unwrap().unwrap();
    assert_eq!(row.model.as_deref(), Some(HIGH));
    assert_eq!(row.model_effort, None);
    assert!(row.model_exact);

    // The host may apply a move whose reply never reaches the daemon. A fresh pass must roll it back
    // without waiting for a turn or attempting the same move again.
    turn("error", T0 + 2.0);
    let uncertain = move_under_override(
        &swarm.db,
        KEY,
        ModelOverride {
            session: "Ann".to_owned(),
            slug: None,
            configured: Some(HIGH.to_owned()),
            back: HIGH.to_owned(),
            back_effort: None,
            back_exact: true,
            model: HIGH.to_owned(),
            reason: "service unavailable".to_owned(),
            since: T0 + 2.0,
        },
        None,
        async {
            fallback
                .move_to(
                    KEY,
                    "Ann",
                    RecordedModel::Exact {
                        model: MODEL,
                        effort: Some("high"),
                    },
                )
                .await?;
            Err(overlord_core::Error::Unanswered(
                "lost switch reply".to_owned(),
            ))
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        uncertain,
        Err(overlord_core::Error::Unanswered(_))
    ));
    episodes.clear();
    let recovered = fallback_idle(
        &swarm.db,
        &swarm.env,
        KEY,
        T0 + 3.0,
        swarm.notify.as_ref(),
        &fallback,
        &mut episodes,
    )
    .await
    .unwrap();
    assert_eq!(recovered.moved, Vec::<String>::new());
    assert!(override_of(&db, KEY, "Ann").unwrap().is_none());
    assert_eq!(host.rpc().sessions["p1"].model.as_deref(), Some(HIGH));

    // Losing the exact effort must refuse the move, not silently run the literal ID.
    list(json!({ (MODEL): [], (HIGH): [] }));
    let stored = fallback_model(&db, KEY).unwrap().unwrap();
    assert!(matches!(
        fallback.resolve(&stored.value, stored.choice).await,
        Err(overlord_core::Error::Refused { .. })
    ));

    // The same text from a legacy writer clears the pair and chooses the literal ID.
    set_setting(&db, &f.env, KEY, FALLBACK_SETTING, HIGH, T0, &writer).unwrap();
    assert_eq!(
        stored_model_choice(&db, KEY, FALLBACK_SETTING).unwrap(),
        None
    );
    let stored = fallback_model(&db, KEY).unwrap().unwrap();
    assert_eq!(
        fallback
            .resolve(&stored.value, stored.choice)
            .await
            .unwrap(),
        SessionModel {
            model: HIGH.to_owned(),
            thinking: None,
        }
    );

    let exact = SessionModel {
        model: HIGH.to_owned(),
        thinking: None,
    };
    plan_set_with_model_choice(
        &db,
        &f.env,
        KEY,
        FALLBACK_SETTING,
        (HIGH, Some(&exact)),
        T0,
        &writer,
    )
    .unwrap();
    unset_setting(&db, &f.env, KEY, FALLBACK_SETTING, T0, &writer).unwrap();
    let stored = fallback_model(&db, KEY).unwrap().unwrap();
    assert_eq!(stored.value, FALLBACK_DEFAULT);
    assert_eq!(stored.choice, None);
}

#[tokio::test]
async fn a_queued_fallback_restore_cannot_switch_a_permanent_restart_back() {
    use std::future::{Future as _, poll_fn};
    use std::task::Poll;

    use tokio::sync::Notify;

    use crate::future::BoxFuture;
    use crate::swarm::models::Catalog;
    use crate::swarm::set_model::{CatalogSource, SetModelOptions, restart_session};

    const BACK: &str = "openrouter/original";
    const REPLACEMENT: &str = "openrouter/replacement";

    #[derive(Debug, Default)]
    struct GatedCatalog {
        entered: Notify,
        release: Notify,
    }

    impl CatalogSource for GatedCatalog {
        fn catalog(&self) -> BoxFuture<'_, Catalog> {
            Box::pin(async {
                self.entered.notify_one();
                self.release.notified().await;
                Ok(Catalog::from([(
                    REPLACEMENT.to_owned(),
                    vec!["low".to_owned()],
                )]))
            })
        }
    }

    let mut f = Fixture::new();
    let picker = f.world.root().join("restore-race-picker.json");
    std::fs::write(
        &picker,
        json!({ "efforts": { (BACK): ["high"], (REPLACEMENT): ["low"] } }).to_string(),
    )
    .unwrap();
    f.env = f
        .env
        .with(crate::catalog::CATALOG_ENV, picker.to_string_lossy());
    let file = f.world.root().join("restore-race.jsonl");
    std::fs::write(&file, "").unwrap();
    let db = f.open_db();
    move_home(&db, KEY, "Ann", "p1", "p1").unwrap();
    write_model(&db, KEY, "Ann", Some(BACK), Some("high")).unwrap();
    crate::store::overrides::put_override(
        &db,
        KEY,
        &ModelOverride {
            session: "Ann".to_owned(),
            slug: Some("finished-ticket".to_owned()),
            configured: Some(BACK.to_owned()),
            back: BACK.to_owned(),
            back_effort: Some("high".to_owned()),
            back_exact: true,
            model: MODEL.to_owned(),
            reason: "service unavailable".to_owned(),
            since: T0,
        },
    )
    .unwrap();
    let host = FakeHost::new();
    {
        let mut rpc = host.rpc();
        let child = rpc.child("p1");
        child.session = Some(file.to_str().unwrap().to_owned());
        child.model = Some(MODEL.to_owned());
    }
    let mut permanent = f.swarm(T0);
    permanent.host = Arc::new(RpcHost::new(
        Arc::new(host.clone()),
        Arc::clone(&permanent.db),
    ));
    let mut daemon = f.swarm(T0);
    daemon.host = Arc::new(RpcHost::new(Arc::new(host.clone()), Arc::clone(&daemon.db)));
    let gate = Arc::new(GatedCatalog::default());
    let options = SetModelOptions {
        force: true,
        catalog: Some(gate.clone()),
        stop: Some(Arc::new({
            let host = host.clone();
            move |pid| host.rpc().kill(pid).map_err(overlord_core::Error::refused)
        })),
        ..SetModelOptions::default()
    };
    let mut restart = Box::pin(restart_session(
        &permanent,
        KEY,
        "Ann",
        Some("openrouter/replacement:low"),
        &options,
    ));
    tokio::select! {
        () = gate.entered.notified() => {}
        result = &mut restart => panic!("restart did not wait for its picker: {result:?}"),
    }

    let fallback = SwarmFallback { swarm: &daemon };
    let mut episodes = FallbackEpisodes::default();
    let mut restore = Box::pin(fallback_idle(
        &daemon.db,
        &daemon.env,
        KEY,
        T0 + 1.0,
        daemon.notify.as_ref(),
        &fallback,
        &mut episodes,
    ));
    let pending = poll_fn(|cx| Poll::Ready(restore.as_mut().poll(cx).is_pending())).await;
    gate.release.notify_one();
    restart.await.unwrap();
    restore.await.unwrap();

    assert!(pending, "the rollback must wait for the in-flight restart");
    assert!(override_of(&db, KEY, "Ann").unwrap().is_none());
    let rpc = host.rpc();
    assert_eq!(rpc.sessions["p1"].model.as_deref(), Some(REPLACEMENT));
    assert_eq!(rpc.sessions["p1"].thinking.as_deref(), Some("low"));
    assert!(!rpc.calls.iter().any(|call| call.starts_with("setModel ")));
}

#[tokio::test]
async fn native_auth_and_model_errors_do_not_surface_as_mimic_failures() {
    let f = Fixture::new();
    let root = f.world.root();
    let env = fake_omp(&f.env, root).with("OVERLORD_MIMIC_URL", "http://127.0.0.1:1");
    for (status, message, wanted) in [
        (
            401,
            "Missing OAuth authentication",
            "Missing OAuth authentication",
        ),
        (
            404,
            "No available model matches the requested selector",
            "check provider authentication, model and effort",
        ),
    ] {
        reply(root, status, &json!({"error": {"message": message}}));
        let e = Omp
            .complete(HIGH, "Synthetic question", Duration::from_secs(2), &env)
            .await
            .unwrap_err();
        assert!(e.message().contains(wanted), "{e}");
        assert!(e.message().contains(HIGH), "{e}");
        assert!(!e.message().contains("Mimic"), "{e}");
    }
}

#[tokio::test]
async fn memory_embeddings_use_the_saved_native_model_and_never_mix_vector_namespaces() {
    let f = Fixture::new();
    let root = f.world.root();
    let env = fake_omp(&f.env, root);
    let db = f.open_db();
    let model = "openrouter/openai/text-embedding-3-small";
    set_setting(
        &db,
        &env,
        KEY,
        MEMORY_EMBEDDER,
        "api",
        T0,
        &Writer::default(),
    )
    .unwrap();
    set_setting(
        &db,
        &env,
        KEY,
        MEMORY_API_MODEL,
        model,
        T0,
        &Writer::default(),
    )
    .unwrap();
    reply(
        root,
        200,
        &json!({"model": model, "data": [
            {"index": 1, "embedding": [0.0, 3.0]},
            {"index": 0, "embedding": [2.0, 0.0]}
        ]}),
    );
    let embedder = embedder_for(&env, &db, KEY).unwrap();
    assert_eq!(embedder.model(), format!("omp:{model}"));
    let texts = vec![
        "First synthetic text".to_owned(),
        "Second synthetic text".to_owned(),
    ];
    assert_eq!(
        embedder.embed(texts.clone(), false).await.unwrap(),
        [vec![1.0, 0.0], vec![0.0, 1.0]]
    );
    let sent = frame(root);
    assert_eq!(sent["path"], "/v1/embeddings");
    assert_eq!(sent["body"], json!({"model": model, "input": texts}));

    reply(
        root,
        200,
        &json!({"model": "another/embedding", "data": [{"index": 0, "embedding": [1.0, 2.0]}]}),
    );
    let failure = embedder
        .embed(vec!["Synthetic recall".to_owned()], true)
        .await
        .unwrap_err();
    assert!(failure.message().contains("different model"));
}

async fn vigie_post(app: &Router, path: &str, body: &Value) -> (StatusCode, Value) {
    let request = Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn vigie_inference_calls_exact_omp_and_cannot_proxy_unrelated_routes_or_tools() {
    let dir = tempfile::tempdir().unwrap();
    let env = fake_omp(&Env::for_tests(), dir.path())
        .with("HOME", dir.path().to_string_lossy())
        .with("TMPDIR", dir.path().to_string_lossy())
        .with("OVERLORD_VIGIE_ENABLED", "on");
    let router = inference::router(env, CancellationToken::new());
    let path = "/v1/responses";
    let input = json!([
        {"role": "user", "content": "Check the synthetic calendar"},
        {"type": "function_call", "id": "fc_1", "call_id": "check1", "name": "get_events", "arguments": "{}"},
        {"type": "function_call_output", "call_id": "check1", "output": "No events"}
    ]);
    let body = json!({"model": HIGH, "input": input, "max_output_tokens": 8000, "tools": [
        {"type": "function", "name": "get_events", "parameters": {"type": "object"}, "strict": false}
    ], "tool_choice": "auto"});
    answer(dir.path(), "Calendar is clear");
    let (status, response) = vigie_post(&router, path, &body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        response["output"][0]["content"][0]["text"],
        "Calendar is clear"
    );
    let captured = frame(dir.path());
    assert_eq!(captured["body"], body);

    for (status, message) in [
        (401, "Missing OAuth authentication"),
        (400, "Model does not support tool calls"),
    ] {
        reply(dir.path(), status, &json!({"error": {"message": message}}));
        let (actual, response) = vigie_post(&router, path, &body).await;
        assert_eq!(actual.as_u16(), status);
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains(message)
        );
    }
    let mut ungranted = body;
    ungranted["tools"][0]["name"] = json!("shell");
    assert_eq!(
        vigie_post(&router, path, &ungranted).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        vigie_post(&router, "/v1/models", &ungranted).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        frame(dir.path()),
        captured,
        "forbidden requests never reach OMP"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_vigie_inference_socket_serves_and_is_removed_on_shutdown() {
    use std::os::fd::AsRawFd;

    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    std::fs::create_dir(&private).unwrap();
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).unwrap();
    // SUN_LEN is shorter than some test sandboxes' TMPDIR. The directory fd is a short alias to the same scratch dir.
    let fd = std::fs::File::open(dir.path()).unwrap();
    let path =
        std::path::PathBuf::from(format!("/proc/self/fd/{}/private/omp.sock", fd.as_raw_fd()));
    let env = Env::for_tests()
        .with("HOME", dir.path().to_string_lossy())
        .with("OVERLORD_VIGIE_ENABLED", "on")
        .with("OVERLORD_VIGIE_OMP_SOCKET", path.to_string_lossy());
    let server = inference::Server::start(&env).unwrap().unwrap();
    let client = reqwest::Client::builder()
        .unix_socket(path.as_path())
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let answer = client
        .post("http://localhost/v1/responses")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);
    server.shutdown().await;
    assert!(!private.join("omp.sock").exists());
}
