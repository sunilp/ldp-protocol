# Changelog

All notable changes to this project follow [Keep a Changelog](https://keepachangelog.com/).

## [Unreleased]

### Changed
- `LdpServer` negotiates the session mode from the ordered `preferred_payload_modes` list in SESSION_PROPOSE, as the Python SDK does. A proposal with no preference (no list and no `payload_mode`, or a list that is empty or not a list) now gets `text`; it used to get `semantic_frame`. Only strings naming a known mode count. (#25)
- The Rust client (`SessionManager`) offers and proposes only the modes it implements, as `preferred_payload_modes`, and holds the mode named in SESSION_ACCEPT's `negotiated_mode`. It refuses a mode other than `text` that it did not propose, and no longer reads `supported_modes` from the capability manifest. (#25)
- The negotiated fallback chain lists each mode once. (#25)

### Fixed
- A Python client proposing only `text` to a Rust server was given `semantic_frame` and refused the session. (#25)

### Deprecated
- The single `payload_mode` key in SESSION_PROPOSE config. The Rust client still sends it, and `LdpServer` reads it when `preferred_payload_modes` is absent. 0.3.0 ships with this fallback; 0.4.0 removes it. (#25)

## [0.2.0] - 2026-03-15

### Added
- Python SDK published to PyPI (`pip install ldp-protocol`)
- HMAC-SHA256 message signing (Rust + Python)
- Delegation contracts with PolicyEnvelope
- Verification status, evidence, lineage on provenance
- Typed failure codes with categories (identity, capability, policy, runtime, quality, session, transport)
- Multi-strategy router (quality, cost, latency, balanced)
- Contract validation with ContractViolationError

## [0.1.0] - 2026-03-08

### Added
- Initial protocol implementation (Rust reference)
- Identity cards with full RFC fields
- Session lifecycle (INITIATING -> PROPOSED -> ACTIVE -> CLOSED)
- Payload mode negotiation with fallback chain (Text + Semantic Frame)
- Provenance tracking on task results
- Trust domain validation (Rule #1: same-domain implicit trust)
- JamJet integration plugin (`register_ldp_jamjet`)
- 17 integration tests (Rust)
