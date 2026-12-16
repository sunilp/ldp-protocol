"""Payload-mode wire contract shared with the Rust SDK.

``tests/fixtures/payload_modes.json`` at the repository root is also read by
``tests/payload_modes_fixture.rs``, so the two SDKs fail CI if they drift apart
on how SESSION_PROPOSE carries payload modes.
"""

import json
from pathlib import Path

import pytest

from ldp_protocol.client import LdpClient
from ldp_protocol.delegate import LdpDelegate
from ldp_protocol.types import (
    LdpEnvelope,
    LdpIdentityCard,
    PayloadMode,
    SessionConfig,
    TrustDomain,
)

FIXTURE = json.loads(
    (Path(__file__).resolve().parents[3] / "tests" / "fixtures" / "payload_modes.json").read_text()
)
NEGOTIATION = FIXTURE["negotiation"]
ACCEPT = FIXTURE["accept"]


class EchoDelegate(LdpDelegate):
    async def handle_task(self, skill, input_data, task_id):
        return {"echo": input_data}, 0.99


def _client(session_config: dict | None = None) -> LdpClient:
    propose = FIXTURE["propose"]
    return LdpClient(
        delegate_id="ldp:delegate:initiator",
        config=SessionConfig.model_validate(session_config or propose["session_config"]),
        trust_domain=TrustDomain(name=propose["trust_domain"]),
    )


def _stub_network(monkeypatch, sent: list, accept_mode: str) -> None:
    """Answer HELLO with the fixture manifest and SESSION_PROPOSE with accept_mode."""

    async def fake_send(self, url, envelope):
        sent.append(envelope)
        if envelope.body.type == "SESSION_PROPOSE":
            body = {"type": "SESSION_ACCEPT", "session_id": "sess", "negotiated_mode": accept_mode}
        else:
            body = {
                "type": "CAPABILITY_MANIFEST",
                "capabilities": {"capabilities": [], "supported_modes": ACCEPT["manifest_modes"]},
            }
        return LdpEnvelope.model_validate({"session_id": "sess", "body": body})

    async def fake_discover(self, url):
        return LdpIdentityCard(
            delegate_id="ldp:delegate:responder",
            name="Responder",
            model_family="test",
            model_version="1.0",
            trust_domain=TrustDomain(name=FIXTURE["propose"]["trust_domain"]),
            context_window=128000,
        )

    monkeypatch.setattr(LdpClient, "send_message", fake_send)
    monkeypatch.setattr(LdpClient, "discover", fake_discover)


@pytest.mark.asyncio
@pytest.mark.parametrize("case", NEGOTIATION["cases"], ids=lambda case: case["name"])
async def test_delegate_negotiates_fixture_case(case):
    delegate = EchoDelegate(
        delegate_id="ldp:delegate:responder",
        name="Responder",
        model_family="test",
        model_version="1.0",
        trust_domain=TrustDomain(name=NEGOTIATION["trust_domain"]),
        supported_payload_modes=[PayloadMode(m) for m in NEGOTIATION["responder_modes"]],
    )
    # Parse the config as it arrives on the wire, not through the typed constructor.
    envelope = LdpEnvelope.model_validate(
        {"session_id": "s1", "body": {"type": "SESSION_PROPOSE", "config": case["config"]}}
    )
    resp = await delegate.handle_message(envelope)
    assert resp.body.type == "SESSION_ACCEPT"
    assert resp.body.negotiated_mode.value == case["negotiated_mode"]


@pytest.mark.asyncio
async def test_client_proposes_the_fixture_config(monkeypatch):
    sent: list = []
    _stub_network(monkeypatch, sent, accept_mode="text")
    client = _client()
    try:
        await client.establish_session("http://remote")
    finally:
        await client.close()

    propose = next(e for e in sent if e.body.type == "SESSION_PROPOSE")
    wire = json.loads(propose.model_dump_json(by_alias=True))
    assert wire["body"]["config"] == FIXTURE["propose"]["config"]


@pytest.mark.asyncio
@pytest.mark.parametrize("case", ACCEPT["cases"], ids=lambda case: case["name"])
async def test_client_takes_its_mode_from_session_accept(monkeypatch, case):
    sent: list = []
    _stub_network(monkeypatch, sent, accept_mode=case["negotiated_mode"])
    # A case may give its own client config; otherwise the shared one.
    client = _client(case.get("session_config"))
    try:
        if case["session_mode"] is None:
            with pytest.raises(ConnectionError, match=r"did not advertise"):
                await client.establish_session("http://remote")
        else:
            session = await client.establish_session("http://remote")
            assert session.payload.mode.value == case["session_mode"]
    finally:
        await client.close()
