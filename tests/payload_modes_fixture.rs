//! Payload-mode wire contract shared with the Python SDK.
//!
//! `tests/fixtures/payload_modes.json` is also read by
//! `sdk/python/tests/test_cross_sdk_payload_modes.py`, so the two SDKs fail CI
//! if they drift apart on how SESSION_PROPOSE carries payload modes.

use ldp_protocol::server::LdpServer;
use ldp_protocol::types::messages::{LdpEnvelope, LdpMessageBody};
use ldp_protocol::types::payload::PayloadMode;
use ldp_protocol::types::session::SessionConfig;
use ldp_protocol::types::trust::TrustDomain;
use ldp_protocol::{LdpAdapterConfig, LdpClient, SessionManager};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/payload_modes.json")).unwrap()
}

fn modes(value: &Value) -> Vec<PayloadMode> {
    serde_json::from_value(value.clone()).unwrap()
}

fn responder(fixture: &Value) -> LdpServer {
    let mut identity = LdpServer::echo_server("ldp:delegate:responder", "Responder")
        .identity()
        .clone();
    identity.trust_domain = TrustDomain::new(fixture["trust_domain"].as_str().unwrap());
    identity.supported_payload_modes = modes(&fixture["responder_modes"]);
    LdpServer::new(identity, Arc::new(|_skill, input| json!({ "echo": input })))
}

async fn propose(server: &LdpServer, config: Value) -> LdpMessageBody {
    let envelope = LdpEnvelope::new(
        "s1",
        "ldp:delegate:initiator",
        "ldp:delegate:responder",
        LdpMessageBody::SessionPropose { config },
        PayloadMode::Text,
    );
    server.handle_message(envelope).await.unwrap().body
}

#[tokio::test]
async fn server_negotiates_each_fixture_case() {
    let fixture = fixture();
    let negotiation = &fixture["negotiation"];
    let server = responder(negotiation);

    for case in negotiation["cases"].as_array().unwrap() {
        let expected: PayloadMode =
            serde_json::from_value(case["negotiated_mode"].clone()).unwrap();
        match propose(&server, case["config"].clone()).await {
            LdpMessageBody::SessionAccept {
                negotiated_mode, ..
            } => assert_eq!(negotiated_mode, expected, "case: {}", case["name"]),
            other => panic!(
                "case {}: expected SESSION_ACCEPT, got {:?}",
                case["name"], other
            ),
        }
    }
}

#[tokio::test]
async fn server_still_reads_legacy_payload_mode_when_list_is_absent() {
    let fixture = fixture();
    let negotiation = &fixture["negotiation"];
    let server = responder(negotiation);
    let domain = negotiation["trust_domain"].clone();

    for (sent, expected) in [
        ("text", PayloadMode::Text),
        ("semantic_frame", PayloadMode::SemanticFrame),
    ] {
        let config = json!({ "payload_mode": sent, "trust_domain": domain });
        match propose(&server, config).await {
            LdpMessageBody::SessionAccept {
                negotiated_mode, ..
            } => assert_eq!(negotiated_mode, expected, "payload_mode: {}", sent),
            other => panic!("expected SESSION_ACCEPT, got {:?}", other),
        }
    }
}

/// A canned responder: answers HELLO with a manifest and SESSION_PROPOSE with
/// SESSION_ACCEPT in `accept_mode`, recording the body of each request.
async fn canned_responder(
    manifest_modes: Vec<PayloadMode>,
    accept_mode: PayloadMode,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();

    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_request(&mut stream).await;
            let envelope: LdpEnvelope = serde_json::from_str(&request).unwrap();
            recorded
                .lock()
                .unwrap()
                .push(serde_json::to_value(&envelope.body).unwrap());
            let body = match envelope.body {
                LdpMessageBody::Hello { .. } => LdpMessageBody::CapabilityManifest {
                    capabilities: json!({
                        "capabilities": [],
                        "supported_modes": manifest_modes,
                    }),
                },
                LdpMessageBody::SessionPropose { .. } => LdpMessageBody::SessionAccept {
                    session_id: envelope.session_id.clone(),
                    negotiated_mode: accept_mode,
                },
                other => panic!("unexpected message: {:?}", other),
            };
            let reply = LdpEnvelope::new(
                &envelope.session_id,
                "ldp:delegate:responder",
                &envelope.from,
                body,
                PayloadMode::Text,
            );
            let reply = serde_json::to_string(&reply).unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            let _ = stream.write_all(response.as_bytes()).await;
        }
    });

    (url, requests)
}

/// The recorded request bodies of one message type.
fn sent(requests: &Mutex<Vec<Value>>, kind: &str) -> Vec<Value> {
    requests
        .lock()
        .unwrap()
        .iter()
        .filter(|body| body["type"] == kind)
        .cloned()
        .collect()
}

/// Read one HTTP request and return its body.
async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).await.unwrap();
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + length || n == 0 {
                return String::from_utf8_lossy(&buf[end + 4..]).into_owned();
            }
        }
        if n == 0 {
            return String::new();
        }
    }
}

fn manager(fixture: &Value) -> SessionManager {
    let session: SessionConfig =
        serde_json::from_value(fixture["propose"]["session_config"].clone()).unwrap();
    manager_with(fixture, session)
}

fn manager_with(fixture: &Value, session: SessionConfig) -> SessionManager {
    SessionManager::new(
        LdpClient::new(),
        LdpAdapterConfig {
            delegate_id: "ldp:delegate:initiator".into(),
            trust_domain: TrustDomain::new(fixture["propose"]["trust_domain"].as_str().unwrap()),
            session,
            ..Default::default()
        },
    )
}

#[tokio::test]
async fn client_proposes_the_fixture_config() {
    let fixture = fixture();
    let (url, requests) = canned_responder(
        modes(&fixture["accept"]["manifest_modes"]),
        PayloadMode::Text,
    )
    .await;

    manager(&fixture).get_or_establish(&url).await.unwrap();

    // The shared config, plus the one-release payload_mode only Rust sends.
    let mut expected = fixture["propose"]["config"].clone();
    expected["payload_mode"] = fixture["propose"]["rust_payload_mode"].clone();
    let proposals = sent(&requests, "SESSION_PROPOSE");
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0]["config"], expected);

    // HELLO offers the same filtered list: no mode the client cannot speak.
    let hellos = sent(&requests, "HELLO");
    assert_eq!(hellos.len(), 1);
    assert_eq!(
        hellos[0]["supported_modes"],
        fixture["propose"]["config"]["preferred_payload_modes"]
    );
}

#[tokio::test]
async fn client_with_no_mode_to_propose_sends_text_as_payload_mode() {
    let fixture = fixture();
    let (url, requests) = canned_responder(
        modes(&fixture["accept"]["manifest_modes"]),
        PayloadMode::Text,
    )
    .await;
    let session = SessionConfig {
        preferred_payload_modes: vec![PayloadMode::SemanticGraph],
        ..Default::default()
    };

    manager_with(&fixture, session)
        .get_or_establish(&url)
        .await
        .unwrap();

    let proposals = sent(&requests, "SESSION_PROPOSE");
    assert_eq!(proposals[0]["config"]["preferred_payload_modes"], json!([]));
    assert_eq!(proposals[0]["config"]["payload_mode"], json!("text"));
}

#[tokio::test]
async fn client_fallback_chain_has_no_duplicates() {
    let fixture = fixture();
    let (url, _) = canned_responder(
        modes(&fixture["accept"]["manifest_modes"]),
        PayloadMode::SemanticFrame,
    )
    .await;
    let session = SessionConfig {
        preferred_payload_modes: vec![
            PayloadMode::SemanticFrame,
            PayloadMode::SemanticFrame,
            PayloadMode::Text,
            PayloadMode::Text,
        ],
        ..Default::default()
    };

    let session = manager_with(&fixture, session)
        .get_or_establish(&url)
        .await
        .unwrap();
    assert_eq!(session.payload.mode, PayloadMode::SemanticFrame);
    assert_eq!(session.payload.fallback_chain, vec![PayloadMode::Text]);
}

#[tokio::test]
async fn client_takes_its_mode_from_session_accept() {
    let fixture = fixture();
    let accept = &fixture["accept"];

    for case in accept["cases"].as_array().unwrap() {
        let accept_mode: PayloadMode =
            serde_json::from_value(case["negotiated_mode"].clone()).unwrap();
        let (url, _) = canned_responder(modes(&accept["manifest_modes"]), accept_mode).await;

        // A case may give its own client config; otherwise the shared one.
        let manager = match case.get("session_config") {
            Some(config) => manager_with(&fixture, serde_json::from_value(config.clone()).unwrap()),
            None => manager(&fixture),
        };
        let result = manager.get_or_establish(&url).await;
        match case["session_mode"].as_str() {
            Some(expected) => {
                let session = result.unwrap_or_else(|e| panic!("case {}: {}", case["name"], e));
                assert_eq!(
                    session.payload.mode.to_string(),
                    expected,
                    "case: {}",
                    case["name"]
                );
            }
            None => {
                let err = result.expect_err(&format!("case {}: expected refusal", case["name"]));
                assert!(
                    err.contains("did not propose"),
                    "case {}: {}",
                    case["name"],
                    err
                );
            }
        }
    }
}
