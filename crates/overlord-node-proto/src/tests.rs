//! The contract: the committed schemas are the ones the types generate, every fixture decodes, round-trips and fits
//! its schemas, and `decode` refuses what the major does not define.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;

fn contract_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contract/node/v1")
}

fn committed_schema(name: &str) -> Value {
    let path = contract_dir().join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; run `just node-schemas`", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// Every fixture, by file name (`<t>.json` or `<t>.<case>.json`); a `.synthetic` marker beside one is no fixture.
fn fixtures() -> BTreeMap<String, Value> {
    let dir = contract_dir().join("fixtures");
    let mut fixtures = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        fixtures.insert(name, serde_json::from_str(&text).unwrap());
    }
    fixtures
}

fn validator(name: &str) -> jsonschema::Validator {
    jsonschema::validator_for(&committed_schema(name)).unwrap()
}

fn errors(validator: &jsonschema::Validator, value: &Value) -> Vec<String> {
    validator
        .iter_errors(value)
        .map(|e| e.to_string())
        .collect()
}

fn hello() -> Value {
    json!({
        "v": 1, "id": "01JF7Q8M2X3Y4Z5A6B7C8D9EZZ", "seq": 1, "node": "nd_a", "t": "hello",
        "body": {
            "majors": [1], "caps": { "nodes": 1 },
            "host": { "os": "linux", "arch": "x86_64", "cpus": 4, "memory_total_bytes": 1,
                "disk_free_bytes": 1, "tools": [] }
        }
    })
}

#[test]
fn the_committed_schemas_are_the_ones_the_types_generate() {
    let bless = std::env::var("OVERLORD_NODE_SCHEMA_BLESS").as_deref() == Ok("1");
    let mut stale = Vec::new();
    for (name, schema) in schemas() {
        let path = contract_dir().join(&name);
        let text = format!("{}\n", serde_json::to_string_pretty(&schema).unwrap());
        if bless {
            std::fs::write(&path, &text).unwrap();
        }
        if std::fs::read_to_string(&path).unwrap_or_default() != text {
            stale.push(name);
        }
    }
    assert!(
        stale.is_empty(),
        "{stale:?} in contract/node/v1 are not the schemas the Rust types generate: run `just node-schemas`"
    );
}

#[test]
fn every_frame_type_has_a_fixture_and_its_own_schema() {
    let fixtures = fixtures();
    for t in FrameType::ALL {
        let name = t.as_str();
        assert!(
            fixtures
                .keys()
                .any(|f| f == &format!("{name}.json") || f.starts_with(&format!("{name}."))),
            "no fixture for t {name} in contract/node/v1/fixtures"
        );
        assert_eq!(
            serde_json::to_value(t).unwrap(),
            json!(name),
            "FrameType::as_str and serde disagree"
        );
        committed_schema(&format!("{name}.schema.json"));
    }
}

#[test]
fn every_fixture_decodes_round_trips_and_fits_the_envelope_and_its_body_schema() {
    let envelope = validator("frame.schema.json");
    for (name, fixture) in fixtures() {
        let frame = decode(&fixture.to_string()).unwrap_or_else(|r| panic!("{name}: {r}"));
        let t = frame.body.frame_type().as_str();
        assert!(
            name.starts_with(&format!("{t}.")),
            "{name} decodes as t {t}"
        );
        assert_eq!(serde_json::to_value(&frame).unwrap(), fixture, "{name}");
        assert_eq!(errors(&envelope, &fixture), Vec::<String>::new(), "{name}");
        let body = validator(&format!("{t}.schema.json"));
        assert_eq!(
            errors(&body, &fixture["body"]),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn an_unknown_type_is_refused_with_unknown_type_never_ignored() {
    let mut frame = hello();
    frame["t"] = json!("teleport");
    let refusal = decode(&frame.to_string()).unwrap_err();
    assert_eq!(refusal.code, ErrorCode::UnknownType);
    assert_eq!(
        refusal.of,
        Some(FrameId("01JF7Q8M2X3Y4Z5A6B7C8D9EZZ".to_owned()))
    );
    assert!(!validator("frame.schema.json").is_valid(&frame));
}

#[test]
fn an_unknown_major_is_refused_with_version_unsupported_before_anything_else() {
    for v in [0, 2, 17] {
        // A later major may change the rest of the envelope: only `v` is read.
        let frame = json!({ "v": v, "id": "x", "t": "teleport", "shape": "new" });
        let refusal = decode(&frame.to_string()).unwrap_err();
        assert_eq!(refusal.code, ErrorCode::VersionUnsupported, "v {v}");
        let body = refusal.to_body();
        assert_eq!(body.majors, vec![MAJOR]);
        assert_eq!(body.of, Some(FrameId("x".to_owned())));
    }
    let mut frame = hello();
    frame["v"] = json!(2);
    assert!(!validator("frame.schema.json").is_valid(&frame));
}

#[test]
fn fields_a_later_minor_adds_are_ignored_on_the_envelope_and_in_bodies() {
    let mut frame = hello();
    frame["trace"] = json!("abc");
    frame["body"]["region"] = json!("eu");
    frame["body"]["host"]["gpu"] = json!({ "model": "m3" });
    let decoded = decode(&frame.to_string()).unwrap();
    assert_eq!(decoded, decode(&hello().to_string()).unwrap());
    assert!(validator("frame.schema.json").is_valid(&frame));
    assert!(validator("hello.schema.json").is_valid(&frame["body"]));
}

#[test]
fn a_known_type_whose_body_does_not_fit_is_malformed() {
    let mut frame = hello();
    frame["body"]["majors"] = json!("one");
    let refusal = decode(&frame.to_string()).unwrap_err();
    assert_eq!(refusal.code, ErrorCode::Malformed);
    assert!(refusal.of.is_some());

    let approve = json!({ "v": 1, "id": "a", "seq": 2, "node": "nd_a", "t": "approve",
        "body": { "request": "r", "command_sha256": "ABC" } });
    assert_eq!(
        decode(&approve.to_string()).unwrap_err().code,
        ErrorCode::Malformed
    );
    assert!(!validator("frame.schema.json").is_valid(&approve));

    for text in [
        "not json",
        "[1]",
        r#"{"id":"a","t":"hello"}"#,
        r#"{"v":1,"id":"a"}"#,
    ] {
        assert_eq!(
            decode(text).unwrap_err().code,
            ErrorCode::Malformed,
            "{text}"
        );
    }
}

#[test]
fn an_encoded_frame_decodes_to_itself() {
    let frame = Frame::new(
        FrameId("01JF7Q8M2X3Y4Z5A6B7C8D9E99".to_owned()),
        9,
        NodeId("nd_a".to_owned()),
        Body::Stop(StopBody {
            session: "S".to_owned(),
            mode: StopMode::Kill,
            deadline_secs: 0,
        }),
    );
    let text = serde_json::to_string(&frame).unwrap();
    assert_eq!(decode(&text).unwrap(), frame);
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["t"],
        json!("stop")
    );
}

#[test]
fn error_codes_are_the_closed_list_the_contract_names() {
    let codes: Vec<Value> = [
        ErrorCode::VersionUnsupported,
        ErrorCode::NodeUnavailable,
        ErrorCode::ApprovalMismatch,
        ErrorCode::StaleEpoch,
        ErrorCode::UnknownType,
        ErrorCode::Unauthenticated,
        ErrorCode::Replay,
        ErrorCode::Malformed,
        ErrorCode::OpFailed,
        ErrorCode::PromptCancelled,
    ]
    .into_iter()
    .map(|c| {
        assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        json!(c.as_str())
    })
    .collect();
    let schema = committed_schema("error.schema.json");
    let committed: Vec<Value> = schema["$defs"]["ErrorCode"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code["const"].clone())
        .collect();
    assert_eq!(committed, codes);
}

#[test]
fn a_digest_is_64_lowercase_hex_digits() {
    let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(Sha256::parse(hex).unwrap().as_str(), hex);
    for bad in [
        &hex[1..],
        &hex.to_uppercase(),
        "",
        &format!("{}g", &hex[1..]),
    ] {
        assert!(Sha256::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_digest_s_bytes_write_as_its_hex() {
    let empty: [u8; 32] = [
        0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9,
        0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52,
        0xb8, 0x55,
    ];
    assert_eq!(
        Sha256::from_digest(empty),
        Sha256::parse("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855").unwrap()
    );
}

/// Every property name a schema declares, at any depth.
fn property_names(schema: &Value, out: &mut Vec<String>) {
    match schema {
        Value::Object(map) => {
            if let Some(Value::Object(properties)) = map.get("properties") {
                out.extend(properties.keys().cloned());
            }
            for value in map.values() {
                property_names(value, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| property_names(item, out)),
        _ => {}
    }
}

/// A machine change's secret (a `sudo` password) is typed on the node's own terminal: no frame, no enrollment message
/// and no challenge has a field to carry one to the central (README 9.1 step 5, decision D12).
#[test]
fn no_message_of_the_contract_has_a_password_field() {
    let mut names = Vec::new();
    for (_, schema) in schemas() {
        property_names(&schema, &mut names);
    }
    assert!(
        names.contains(&"command".to_owned()),
        "the walk reads the approval body"
    );
    let carriers: Vec<&String> = names
        .iter()
        .filter(|name| {
            let name = name.to_lowercase();
            name.contains("password") || name.contains("passphrase") || name.contains("passwd")
        })
        .collect();
    assert_eq!(carriers, Vec::<&String>::new());
}

#[test]
fn an_enroll_request_and_reply_round_trip_and_fit_their_schemas() {
    let key = "A".repeat(43);
    let request = json!({ "v": 1, "code": "ovl_ne_x", "public_key": key });
    let decoded: enroll::EnrollRequest = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(decoded.public_key, enroll::NodePublicKey(key));
    assert_eq!(serde_json::to_value(&decoded).unwrap(), request);
    let schema = validator("enroll-request.schema.json");
    assert_eq!(errors(&schema, &request), Vec::<String>::new());
    for bad in [
        json!({ "v": 2, "code": "c", "public_key": "A".repeat(43) }),
        json!({ "v": 1, "code": "c", "public_key": "A".repeat(42) }),
        json!({ "v": 1, "code": "c", "public_key": format!("{}=", "A".repeat(42)) }),
        json!({ "v": 1, "public_key": "A".repeat(43) }),
    ] {
        assert_ne!(errors(&schema, &bad), Vec::<String>::new(), "{bad}");
    }
    let reply = json!({
        "node": "nd_0123",
        "mimic": { "url": "https://mimic.example.ts.net", "key": "sk-hub-secret" },
    });
    let decoded: enroll::EnrollReply = serde_json::from_value(reply.clone()).unwrap();
    assert_eq!(decoded.node, NodeId("nd_0123".to_owned()));
    assert_eq!(
        decoded.mimic.as_ref().map(|m| m.url.as_str()),
        Some("https://mimic.example.ts.net")
    );
    assert!(
        !format!("{decoded:?}").contains("sk-hub-secret"),
        "Debug leaves the hub key out"
    );
    let schema = validator("enroll-reply.schema.json");
    assert_eq!(errors(&schema, &reply), Vec::<String>::new());
    let older = json!({ "node": "nd_0123" });
    assert_eq!(
        errors(&schema, &older),
        Vec::<String>::new(),
        "a central older than nodes' hub keys still answers v1"
    );
    let decoded: enroll::EnrollReply = serde_json::from_value(older.clone()).unwrap();
    assert_eq!(decoded.mimic, None);
    assert_eq!(decoded.central_key, None);
    assert_eq!(serde_json::to_value(&decoded).unwrap(), older);
    let keyed = json!({
        "node": "nd_0123",
        "mimic": { "url": "https://mimic.example.ts.net", "key": "k" },
        "central_key": "B".repeat(43),
    });
    let decoded: enroll::EnrollReply = serde_json::from_value(keyed.clone()).unwrap();
    assert_eq!(
        decoded.central_key,
        Some(enroll::CentralPublicKey("B".repeat(43)))
    );
    assert_eq!(serde_json::to_value(&decoded).unwrap(), keyed);
    assert_eq!(errors(&schema, &keyed), Vec::<String>::new());
}

/// A sealed offer, answer and accept round-trip and fit their schemas; a legacy offer and answer (no keys) still
/// decode, so a node and a central of an earlier release still meet.
#[test]
fn a_sealed_handshake_s_messages_round_trip_and_fit_their_schemas_and_legacy_ones_still_decode() {
    let offer = json!({
        "v": 1, "challenge": "A".repeat(43), "ephemeral": "E".repeat(43), "central_key": "C".repeat(43),
    });
    let decoded: enroll::ChallengeOffer = serde_json::from_value(offer.clone()).unwrap();
    assert_eq!(
        decoded.ephemeral,
        Some(enroll::EphemeralKey("E".repeat(43)))
    );
    assert_eq!(serde_json::to_value(&decoded).unwrap(), offer);
    assert_eq!(
        errors(&validator("challenge-offer.schema.json"), &offer),
        Vec::<String>::new()
    );
    let legacy: enroll::ChallengeOffer =
        serde_json::from_value(json!({ "v": 1, "challenge": "A".repeat(43) })).unwrap();
    assert_eq!((legacy.ephemeral, legacy.central_key), (None, None));

    let answer =
        json!({ "v": 1, "node": "nd_1", "signature": "A".repeat(86), "ephemeral": "N".repeat(43) });
    let decoded: enroll::ChallengeAnswer = serde_json::from_value(answer.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), answer);
    assert_eq!(
        errors(&validator("challenge-answer.schema.json"), &answer),
        Vec::<String>::new()
    );

    let accept = json!({ "v": 1, "signature": "S".repeat(86) });
    let decoded: enroll::ChallengeAccept = serde_json::from_value(accept.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), accept);
    let schema = validator("challenge-accept.schema.json");
    assert_eq!(errors(&schema, &accept), Vec::<String>::new());
    assert_ne!(
        errors(&schema, &json!({ "v": 1, "signature": "S".repeat(85) })),
        Vec::<String>::new()
    );
}

/// The handshake's signed bytes are pinned: the node and the central must sign and verify the same ones, each side's
/// signature is over its own marked bytes, and every field is in them.
#[test]
fn a_handshake_s_signed_bytes_hold_every_field_and_name_the_signer() {
    let handshake = enroll::Handshake {
        node: NodeId("nd_1".to_owned()),
        challenge: enroll::Challenge("ch".to_owned()),
        central_ephemeral: enroll::EphemeralKey("ce".to_owned()),
        node_ephemeral: enroll::EphemeralKey("ne".to_owned()),
        central_key: enroll::CentralPublicKey("ck".to_owned()),
    };
    assert_eq!(
        handshake.bytes(),
        b"overlord-node/1 handshake\nnd_1\nch\nce\nne\nck".to_vec()
    );
    assert_eq!(
        handshake.node_signed_bytes(),
        b"overlord-node/1 handshake\nnd_1\nch\nce\nne\nck\nsigned by the node".to_vec()
    );
    assert_eq!(
        handshake.central_signed_bytes(),
        b"overlord-node/1 handshake\nnd_1\nch\nce\nne\nck\nsigned by the central".to_vec()
    );
    let mut other = handshake.clone();
    other.node_ephemeral = enroll::EphemeralKey("nf".to_owned());
    assert_ne!(other.bytes(), handshake.bytes());
}

#[test]
fn a_challenge_offer_and_answer_round_trip_and_fit_their_schemas() {
    let offer = json!({ "v": 1, "challenge": "A".repeat(43) });
    let decoded: enroll::ChallengeOffer = serde_json::from_value(offer.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), offer);
    let schema = validator("challenge-offer.schema.json");
    assert_eq!(errors(&schema, &offer), Vec::<String>::new());
    assert_ne!(
        errors(&schema, &json!({ "v": 2, "challenge": "A".repeat(43) })),
        Vec::<String>::new()
    );
    let answer = json!({ "v": 1, "node": "nd_1", "signature": "A".repeat(86) });
    let decoded: enroll::ChallengeAnswer = serde_json::from_value(answer.clone()).unwrap();
    assert_eq!(decoded.node, NodeId("nd_1".to_owned()));
    assert_eq!(serde_json::to_value(&decoded).unwrap(), answer);
    let schema = validator("challenge-answer.schema.json");
    assert_eq!(errors(&schema, &answer), Vec::<String>::new());
    assert_ne!(
        errors(
            &schema,
            &json!({ "v": 1, "node": "nd_1", "signature": "A".repeat(85) })
        ),
        Vec::<String>::new()
    );
}

/// The bytes a node signs are pinned: the node and the central must sign and verify the same ones.
#[test]
fn a_challenge_s_signed_bytes_name_the_protocol_the_purpose_and_the_node() {
    let challenge = enroll::Challenge("AAAA".to_owned());
    assert_eq!(
        challenge.signed_bytes(&NodeId("nd_1".to_owned())),
        b"overlord-node/1 challenge\nnd_1\nAAAA".to_vec()
    );
    assert_ne!(
        challenge.signed_bytes(&NodeId("nd_1".to_owned())),
        challenge.signed_bytes(&NodeId("nd_2".to_owned()))
    );
}

#[test]
fn a_snapshot_op_from_before_its_generated_list_still_decodes_with_none() {
    let frame = json!({
        "v": 1, "id": "01JF7Q8M2X3Y4Z5A6B7C8D9EZZ", "seq": 2, "node": "nd_a", "t": "op",
        "body": { "replica": "folders/a", "epoch": 1, "op": { "kind": "snapshot" } }
    });
    let decoded = decode(&frame.to_string()).unwrap();
    let Body::Op(op) = &decoded.body else {
        panic!("{decoded:?} is not an op");
    };
    assert_eq!(
        op.op,
        Op::Snapshot {
            generated: Vec::new()
        }
    );
    assert_eq!(serde_json::to_value(&decoded).unwrap(), frame);
    assert!(validator("op.schema.json").is_valid(&frame["body"]));
}
