# Printer-initiated connections (push instead of poll)

Documentation for making Prusa printers send their data to Starstar, instead of
Starstar polling PrusaLink.

The MK4 firmware already contains a client that connects out to a server and
streams state ("Connect"). It can be pointed at any host with an INI file on a
USB stick. Starstar needs to implement the server side of that protocol. No
firmware change is required to start.

| Document | Audience | Content |
|---|---|---|
| [`wire-protocol.md`](wire-protocol.md) | server developers | byte-exact protocol: registration, WebSocket handshake, framing, every message and command |
| [`openapi.yaml`](openapi.yaml) | server developers, tooling | OpenAPI 3.1 description of the endpoints and all message schemas |
| [`provisioning.md`](provisioning.md) | operators | INI file, TLS and certificate rules, token handling, limits |
| [`implementation-guide.md`](implementation-guide.md) | server developers | where the code goes, how it maps onto `printers/*`, security, tests, order of work |

## Scope and status

* Source: Prusa-Firmware-Buddy tag `v8.0.3` (commit `7d9a6f1e1`), MK4 build.
  Files read: `src/connect/*`, `src/common/http/*`, `src/transfers/*`,
  `src/gui/screen_menu_connect.cpp`.
* **Nothing here has been run against a real printer yet.** The "Unverified"
  section of the wire protocol and the open questions in the implementation guide
  say what to confirm first.
* The MK4 uses the WebSocket mode. The HTTP-only mode is documented for
  completeness and is not needed.
* PrusaLink polling stays. This work adds a second transport.
* Camera pictures are not part of this protocol.

## Quick reference

* Printer connects to `https://<host>:<port>/p/ws` (or plain HTTP). It sends
  `Fingerprint` (16 chars) and `Token` (at most 20 chars) headers.
* Server answers `101` with subprotocol `prusa-connect`.
* Printer sends JSON text frames: telemetry and events.
* Server sends `J`/`G`/`T` messages: `type + 8 hex id + payload`. Keep `J`/`G`
  under 512 bytes. One command in flight.
* TLS 1.2, ECDSA certificate, the single cipher suite
  `ECDHE-ECDSA-AES128-GCM-SHA256`.
* Pairing: `POST /p/register` returns a `Code` header; the printer then polls
  `GET /p/register` until a `Token` header arrives.

## Regenerating the checks

```sh
uv run --with openapi-spec-validator python -I -c \
  "import yaml; from openapi_spec_validator import validate; \
   validate(yaml.safe_load(open('docs/printer-connect/openapi.yaml'))); print('ok')"
```
