# Implementation guide: printers push to Starstar

For Starstar developers. Read [`wire-protocol.md`](wire-protocol.md) first. This
page says where the work goes in the code, in what order, and how to test it.

The code references are to the Starstar tree at the time of writing
(`crates/api/src/printers/*`, `routes/*`, `store.rs`). Re-check names before you
start.

## 1. What changes

Today Starstar **polls**: every operation in `printers/*` takes a
`StoredPrinter`, builds a `PrusaLinkClient` from its host and password, and
calls the printer over HTTP Digest.

With this work a printer **pushes**: it opens a WebSocket to Starstar, streams
telemetry and events, and obeys commands. Starstar keeps the latest state in
memory and answers reads from it.

Benefits: live state without polling, state for printers that Starstar cannot
reach (NAT, other VLAN), and an upload path where the printer pulls the file.
Cost: Starstar now holds long-lived connections and a per-printer state machine.

PrusaLink keeps working. Polling stays as a second transport, and a printer
record picks one.

## 2. Components

```
                   +------------------------------------------+
printer --TLS--->  | connect listener  /p/register  /p/ws     |
                   |   |                                      |
                   |   v                                      |
                   | session task (one per printer)           |
                   |   - decodes frames, updates Snapshot     |
                   |   - command queue, one in flight         |
                   |   - serves file segments                 |
                   +------------------+-----------------------+
                                      |
                  Snapshot + commands | (same trait the HTTP/MCP code uses)
                                      v
                   +------------------------------------------+
                   | printers::* operations (roles, audit)    |
                   +------------------------------------------+
```

New module, suggested path: `crates/api/src/connect/`.

| File | Responsibility |
|---|---|
| `mod.rs` | `ConnectHub`: map of fingerprint to live session; `AppState` holds one |
| `register.rs` | `POST/GET /p/register`, code table, token issue |
| `ws.rs` | upgrade handler, auth, spawns the session |
| `frame.rs` | `ServerMessage` encode (`J`/`G`/`T`), `PrinterMessage` decode |
| `session.rs` | the per-printer task, command correlation, timeouts |
| `snapshot.rs` | `Snapshot` struct, merge rules for `INFO` and telemetry |
| `serve_file.rs` | answer `SegmentRequest` from the library |
| `wire.rs` | serde types for telemetry, events and commands (mirror `openapi.yaml`) |

Mirror `prusalink/wire.rs`: keep serde types separate from the
`starstar_shared` types the rest of the code uses.

## 3. A transport behind the existing operations

The operations in `printers/*` are the single place roles are checked and are
shared by HTTP and MCP. Keep that. Change what they call underneath.

Introduce one abstraction, for example:

```rust
pub(crate) enum Link {
    Poll(PrusaLinkClient),
    Push(ConnectHandle), // sender into the session + read access to Snapshot
}
```

`printers::client(state, &printer)` becomes `printers::link(state, &printer)`
and returns a `Link`. Each operation matches on it. Add the push arm one
operation at a time. Operations not yet ported return `ApiError::Unsupported`
for push printers instead of failing obscurely.

### 3.1 Mapping

| Starstar operation | Poll (today) | Push |
|---|---|---|
| `printer_info` | `/api/version`, `/api/v1/info` | `INFO` event in `Snapshot` (firmware, `sn`, hostname, nozzle) |
| `printer_status` | `/api/v1/status` | telemetry: `state`, `tools.0.nozzle_temp`, `nozzle_target_temp`, `temp_bed`, `target_bed` |
| `printer_storage` | `/api/v1/storage` | `INFO.storages` (only `/usb`; `free_space` only) |
| `current_job` | `/api/v1/job` | telemetry `job_id`, `progress`, `time_printing`, `time_remaining`; `JOB_INFO` for the file name |
| `pause_job`, `resume_job`, `stop_job` | `PUT/DELETE /api/v1/job/{id}` | commands `PAUSE_PRINT`, `RESUME_PRINT`, `STOP_PRINT`. These act on the current job; check `job_id` against the snapshot first |
| `continue_job` | `PUT .../continue` | `DIALOG_ACTION` with the button from the open dialog |
| `current_transfer` | `/api/v1/transfer` | telemetry `transfer_*` and `TRANSFER_INFO` |
| `cancel_transfer` | `DELETE /api/v1/transfer/{id}` | `STOP_TRANSFER` |
| list files | `/api/v1/files/{storage}/{path}` | `SEND_FILE_INFO` for a folder; reply `FILE_INFO.children` |
| file detail and preview | `/api/v1/files/...` | `SEND_FILE_INFO` for the file; `preview` is base64 PNG |
| delete file / folder, create folder | `DELETE`/`PUT` | `DELETE_FILE`, `DELETE_FOLDER`, `CREATE_FOLDER` |
| upload | `PUT /api/v1/files/...` | `START_INLINE_DOWNLOAD`, then serve segments (section 6) |
| start print | `POST /api/v1/files/...` | `START_PRINT` (a path already on the stick) |
| cameras | PrusaLink camera API | **not part of this protocol**; leave as it is |
| update | PrusaLink | not covered; do not port |

Two state vocabularies exist. PrusaLink uses its own state names; Connect uses
`IDLE`, `PRINTING`, `PAUSED`, `FINISHED`, `STOPPED`, `READY`, `ERROR`, `BUSY`,
`ATTENTION`. Map them in one function and put the mapping table in a test.

Telemetry carries no printer-wide "storage total", no camera list and no file
list. Do not invent them; return `null` or `Unsupported`.

## 4. Session task

One tokio task per connected printer.

* **Auth on upgrade.** Read `Fingerprint` (16 chars) and `Token`. Look the
  printer up by fingerprint prefix, then compare the token hash in constant
  time. Reply `401` for a bad token and `403` for an unknown fingerprint. Never
  say which of the two was wrong in the body.
* **One session per printer.** If a second connection arrives for the same
  printer, close the older one. A printer that lost its network reconnects
  before the old TCP connection times out.
* **First message.** The printer sends `INFO` first. Treat the printer as
  online after it arrives. Send `SEND_INFO` yourself if you have none after 5 s.
* **Snapshot.** Merge telemetry and events as described in the wire protocol:
  `null` in `INFO.tools` removes a tool, a missing key keeps it. Reduced
  telemetry does not clear temperatures. Stamp `last_seen` on every message.
* **Liveness.** The printer sends something at least every 15 s (a telemetry
  or, after 15 s of silence, a Ping). Mark offline after about 45 s with no
  frame. Send your own Ping every 30 s to detect half-open connections.
* **Commands.**
  * Keep a FIFO per printer and **one command in flight**. The firmware answers
    `Processing other command` otherwise.
  * Allocate a command id from a per-printer counter, never `0` (the printer uses
    `0` for "unknown id").
  * Complete the command on the first of `FINISHED`, `FAILED`, `REJECTED`, or
    the command's data event (see the "Success reply" column in the protocol).
    `ACCEPTED` means queued, not done: keep waiting.
  * Correlate by `command_id`. Events without one belong to the printer's own
    activity; apply them to the snapshot only.
  * Time out after 30 s (longer for `START_INLINE_DOWNLOAD`).
  * Do not send `RESET_PRINTER` through a general-purpose path; it has no reply.
* **Send limits.** `J`, `G` and `F` payloads are at most 512 bytes. Reject
  larger ones before sending. `T` messages at most 4096 bytes.
* **Back-pressure.** Bound the per-session queue and the outbound channel.

### 4.1 axum and WebSocket notes

* axum 0.8 `WebSocketUpgrade` works. Enable the `ws` feature.
* Negotiate the subprotocol with `.protocols(["prusa-connect"])`. The printer
  requires it in the `101` response.
* Do not enable compression. The firmware rejects RSV bits.
* axum writes unmasked server frames and reassembles the printer's fragmented
  messages. Both match what the firmware needs.
* The printer's HTTP requests use `Transfer-Encoding: chunked`. hyper accepts
  this. A reverse proxy must too.

## 5. Registration and provisioning

* **Table** `connect_registrations`: `code` (unique, 25 chars max), `fingerprint`,
  `sn`, `printer_type`, `firmware`, `created_at`, `claimed_by`,
  `printer_name`, `token` (cleared after delivery). Expire after 15 minutes.
* `POST /p/register`: create a row, return `Code`. Use 8-12 uppercase
  alphanumeric characters (no `0/O/1/I`). Rate-limit by source IP and by
  fingerprint.
* `GET /p/register`: `204` while unclaimed; on claim, mint a token, store only its
  hash, return it once in `Token`, then delete the plaintext.
* **Claim** is an authenticated Starstar action (admin): web page and CLI
  `starstar printer connect claim <code> --name <printer>`. It creates or updates
  the printer record and binds the fingerprint.
* **Offline alternative:** `starstar printer connect-config <name>` mints a token
  and prints the INI of [`provisioning.md`](provisioning.md).
* **Token rules:** 20 chars from `[A-Za-z0-9]`, CSPRNG, stored hashed.
* **Schema.** Add to the printer record: `link` (`poll` or `push`),
  `fingerprint` (nullable, unique), `connect_token_hash`, `connect_last_seen`.
  Existing rows stay `poll`. Keep `host/username/password`: a push printer may
  also have PrusaLink credentials, and `INFO.api_key` provides the password.

## 6. Serving files

This replaces Starstar uploading over PrusaLink.

1. Operator uploads `foo.bgcode` through `files upload`. Starstar knows the
   library file id and its size.
2. Starstar sends `START_INLINE_DOWNLOAD` with `path=/usb/<name>`,
   `orig_size=<bytes>`, `team_id=<printer id or 0>`, `hash=<short id, <=28 chars>`.
   Never reuse the file's content hash blindly if it exceeds 28 characters;
   use a short id from the library.
3. On `TRANSFER_INFO`, wait for `SegmentRequest` messages. The first carries
   `hash`, `team_id`, `transfer_id`. Look the file up by `hash` and check that
   `team_id` matches what you sent.
4. For each request, read bytes `start..=end` and send them as `T` messages of
   at most 4096 bytes, each prefixed `T` + the request's `file_id` as 8 hex
   digits. The total must equal `end - start + 1`.
5. On any problem, send a `T` message with an empty payload. The printer fails the
   transfer.
6. `TRANSFER_FINISHED` ends it; `TRANSFER_ABORTED` carries `machine_reason`.

Handle at most one download per printer. Reject a second upload with a clear
error while `current_transfer` is active. Reject names that already exist unless
the user passed `--overwrite` (delete first, then download; the firmware refuses
an existing file with `FILE_EXISTS`).

`path` must be under `/usb/`, the extension must be a print or `.bbf` file, and
the stick must be inserted (`INFO.storages` non-empty).

## 7. Security

* The `Token` is the only credential. Hash it, compare in constant time, never
  log it, never echo it in errors.
* Bind each token to its fingerprint. Drop the session on mismatch.
* `INFO.api_key` is the PrusaLink password. Treat it as a secret: store it like the
  existing printer password, redact it in logs and traces.
* The printer's file paths and names come from a device you do not fully control.
  Validate them before using them as keys or file names on the Starstar side.
* All Starstar-originated paths must start with `/usb/` and contain no `..`.
  The firmware also enforces `/usb/`, but do not rely on that.
* Per-command roles follow the existing `Role` checks in `printers/*`. The new
  listener has no user identity; it is printer-authenticated only. Never let a
  printer session call a user-level operation.
* Put limits on frame and message size (at least 64 KiB per message from the
  printer, which is more than the firmware sends except for thumbnails) and on
  sessions per source address.
* TLS: see [`provisioning.md`](provisioning.md). If a reverse proxy terminates
  TLS, it must present an ECDSA certificate, speak TLS 1.2, pass WebSocket
  upgrades and accept chunked request bodies.

## 8. Testing

1. **Fixtures.** Put captured and hand-written JSON in `crates/api/tests/connect/`.
   Start from the examples in the wire protocol. Round-trip them through the
   `wire.rs` types.
2. **Framing tests.** Encode `J`/`G`/`T`; decode fragmented printer messages;
   reject oversize payloads.
3. **Simulated printer.** A test client that does the registration, the upgrade
   (with a correct `Sec-WebSocket-Key`), sends `INFO` then telemetry, and
   answers `SEND_INFO`, `START_PRINT`, `START_INLINE_DOWNLOAD`. Drive the whole
   stack through it, including reconnects and a dropped connection mid-transfer.
4. **Contract test.** Validate every fixture against `openapi.yaml` schemas.
5. **Real printer checklist** (do this early, with a spare stick):
   * Install the INI, enable Connect, see `INFO` arrive.
   * Record the raw frames of 10 minutes of idle and of a short print. Commit them
     as fixtures. Update the "Unverified" list in the wire protocol.
   * `PAUSE_PRINT`, `RESUME_PRINT`, `STOP_PRINT` during a small print.
   * Download a 100 KB and a 50 MB file; pull the network cable mid-way.
   * Wrong token, wrong fingerprint, bad certificate: confirm the on-screen error.

## 9. Order of work

| Step | Deliverable | Done when |
|---|---|---|
| 1 | `wire.rs`, `frame.rs`, fixtures | fixtures round-trip and validate against `openapi.yaml` |
| 2 | `/p/ws` accepting a simulated printer, snapshot only | `printer status` works for a push printer in tests |
| 3 | Register flow and token issue, schema migration | a real MK4 pairs and shows online |
| 4 | Read operations ported to `Link` | status, info, job, storage, files list from a real MK4 |
| 5 | Commands: pause/resume/stop/start/delete | exercised on a real MK4 |
| 6 | File serving (section 6) | a real upload and print completes |
| 7 | CLI/web/MCP polish, docs, skill update | `skills/starstar/*` updated (see `AGENTS.md`) |

Update `skills/starstar/` (`SKILL.md`, `references/commands.md`,
`references/mcp.md`) whenever a CLI command, flag or MCP tool changes, as the
repository's `AGENTS.md` requires.

## 10. Open questions

* Does a real MK4 send everything the firmware code says it does? (Capture.)
* Does an MK4S or MK3.9 report a different `printer_type`? Starstar's own
  `PrinterKind` cannot tell MK4 from MK4S today; `printer_type` may fix that.
* Will long host names work, given the 20-character stored host? Test before
  choosing a server name.
* Should Starstar accept more than one printer per token? The firmware allows it,
  but fingerprints make that unnecessary. Recommend no.
* Cameras: Prusa Connect receives camera pictures through a different API that is
  not in the firmware. Decide separately whether Starstar needs one.
