# Printer-initiated protocol: wire format

This is the exact byte-level protocol the Prusa Buddy firmware speaks when it
pushes data to a server instead of being polled. It is the firmware's
"Connect" client. Starstar implements the server side of it.

Everything here was read from the firmware source (`src/connect/`,
`src/common/http/`, `src/transfers/`) at tag `v8.0.3` (commit `7d9a6f1e1`) for
the MK4 build. It has **not** yet been checked against a live printer. Where
the source leaves a point open, the text says so under "Unverified".

Machine-readable summary: [`openapi.yaml`](openapi.yaml). Provisioning and TLS:
[`provisioning.md`](provisioning.md). Build plan: [`implementation-guide.md`](implementation-guide.md).

## 1. Roles and transport

The printer is the HTTP/WebSocket **client**. Starstar is the **server**. The
printer opens every connection. Starstar never connects to the printer in this
mode.

| Item | Value |
|---|---|
| Scheme | HTTPS (`tls=1`, default) or plain HTTP (`tls=0`) |
| Port | `port` from the config; if `0`, 443 for TLS and 80 for plain |
| HTTP | HTTP/1.1, keep-alive |
| Request bodies | `Transfer-Encoding: chunked`, `Content-Type: application/json` |
| Hostname | Sent as `Host:`, and as the TLS server name when TLS is on |

The MK4 build has `WEBSOCKET()` enabled, so after registration all traffic runs
over one WebSocket (`GET /p/ws`). The plain HTTP endpoints `/p/telemetry` and
`/p/events` exist in the firmware only when `WEBSOCKET()` is off (iX). They are
described in [section 9](#9-legacy-http-mode-not-used-by-mk4) for completeness.
**An MK4 server needs `/p/register` and `/p/ws` only.**

### 1.1 Headers on every request

| Header | Value |
|---|---|
| `Host` | configured host name |
| `Connection` | `keep-alive` (HTTP) or `upgrade` (WebSocket handshake) |
| `User-Agent-Printer` | printer model id string |
| `User-Agent-Version` | full firmware version, for example `8.0.3+17111` |
| `Fingerprint` | **first 16 characters** of the printer fingerprint (see 1.2) |
| `Token` | the 20-character-or-shorter token (not sent on `/p/register`) |

### 1.2 Identity

* `sn` — printer serial number, from OTP.
* `fingerprint` — 50 characters. SHA-256 over the STM32 UUID, the MAC address
  and the serial number, then re-encoded 5 bits at a time into a 32-symbol
  alphabet. Stable for the life of the board. The full 50 characters appear in
  the registration body and in the `INFO` event. The `Fingerprint` **header**
  carries only the first 16.
* `token` — opaque string, at most **20** characters, issued by the server
  during registration (or typed into `prusa_printer_settings.ini`). It is the
  credential. The firmware stores it in EEPROM.

Identify a printer by `fingerprint` (16-character prefix in headers, full value
in bodies). Authenticate it by `Token`. Check both on every request.

## 2. Registration

Registration is started by the user on the printer menu. It is plain HTTP(S),
independent of the WebSocket.

1. Printer: `POST /p/register`, JSON body:

   ```json
   {"sn":"CZPX1234X004XK56789","fingerprint":"<50 chars>","printer_type":"1.4.0","firmware":"8.0.3+17111"}
   ```

   Response `200 OK` with header `Code: <up to 25 chars>`. The body is ignored.
   Any other status is a server error to the printer. No `Code` header is also
   an error. The printer shows the code on screen.

2. The user enters the code in the server's web UI, which binds the code to a
   printer record.

3. Printer polls every **5 seconds**: `GET /p/register` with header
   `Code: <code>`. No body.

   | Response | Meaning |
   |---|---|
   | `202 Accepted` or `204 No Content` | not claimed yet, keep polling |
   | `200 OK` with header `Token: <token>` | claimed; printer stores the token and sets Connect to enabled |
   | anything else | error; the printer shows an error and stops after retries |

   The printer closes the connection after each registration response, so the
   server may send a body and need not read the request body fully.

Registration is optional. The same token can be installed offline through the
INI file ([`provisioning.md`](provisioning.md)).

`printer_type` is `type.version.subversion` from the build (MK4 is `1.4.0`).

## 3. WebSocket handshake

After a token exists and Connect is enabled, the printer requests:

```
GET /p/ws HTTP/1.1
Host: <host>
Connection: upgrade
User-Agent-Printer: <model>
User-Agent-Version: <fw version>
Fingerprint: <16 chars>
Token: <token>
Upgrade: websocket
Sec-WebSocket-Key: <base64, 16 random bytes>
Sec-WebSocket-Version: 13
Sec-WebSocket-Protocol: prusa-connect
```

The server must answer `101 Switching Protocols` with **all** of:

* `Upgrade: websocket`
* `Connection: Upgrade`
* `Sec-WebSocket-Accept: base64(SHA-1(Sec-WebSocket-Key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"))`
* `Sec-WebSocket-Protocol: prusa-connect`

If any is missing or wrong, the printer drops the connection and reports a server
error. Other outcomes:

| Server status | Printer treats it as |
|---|---|
| `101` and all headers right | connected |
| `400` | internal error, event refused |
| `401`, `403` | authentication error (shown to the user) |
| anything else | server error |

A body after the `101` is read and discarded.

## 4. WebSocket framing rules

The firmware has a deliberately small WebSocket implementation. A server must
stay inside these limits.

**Printer to server**

* Frames are masked, as the RFC requires.
* Data messages are **Text** frames carrying one JSON object. A message may be
  split into several frames: the first is Text, the rest are Continuation, and
  `FIN` is set on the last. Each frame holds at most 512 bytes of JSON.
* The printer sends an empty **Ping** after 15 seconds without sending
  anything. It answers server Pings with a Pong carrying the same payload.
* Server Pings must have a payload of at most 125 bytes.

**Server to printer**

* Frames **must not** be masked. A masked frame is a protocol error and the
  printer drops the connection.
* No extensions: RSV1-3 must be 0.
* Payload length must fit the 16-bit form (at most 65535). The 64-bit length
  form is rejected.
* Control frames (Ping, Pong, Close) may come at any time, including between
  the fragments of a data message. A Close makes the printer drop the
  connection and reconnect.
* Pong frames are ignored. Send Pings if you want to probe the printer.

If the connection breaks the printer reconnects. After 10 seconds without a
successful exchange it also restarts with a new `INFO` event. A message the
printer cannot deliver is retried with exponential back-off, and dropped after 5
failed attempts, except `INFO`.

## 5. Server to printer messages

Each data message is one frame (or a fragmented sequence) with this layout:

```
byte 0       type: 'J' | 'G' | 'F' | 'D' | 'T'
bytes 1..8   command id: 8 hex digits, no 0x prefix (a 32-bit value)
bytes 9..    payload
```

Any other type gets a `REJECTED` event with reason `Unrecognized type of
message`. A message shorter than 9 bytes, or with a command id that is not hex,
gets a `REJECTED` event with command id `0`.

| Type | Payload | Printer behaviour |
|---|---|---|
| `J` | JSON command ([section 6](#6-commands-j)) | parsed and run |
| `G` | G-code text | queued to run in the background; reply `ACCEPTED` |
| `F` | G-code text, "forced" | handled exactly like `G` today |
| `D` | any text | logged and ignored |
| `T` | raw file bytes ([section 8](#8-file-download-inline)) | written to the file being downloaded |

**Size limit.** For `J`, `G` and `F` the payload must be at most **512 bytes**.
A larger message is answered with `REJECTED` (`Oversized command`) and ignored.
`T` messages have no such limit and are consumed in pieces.

**One at a time.** The printer holds one command in a shared buffer. If a `J`,
`G` or `F` message arrives while the previous one is still being processed, the
printer answers `REJECTED` with reason `Processing other command`. Servers
should wait for the reply to a command before sending the next one. If the
printer is in an error state it refuses all but a short allow-list of commands
(`Won't accept commands in error state`).

The command id is chosen by the server. The printer echoes it as `command_id`
in every reply to that command.

## 6. Commands (`J`)

Payload shape:

```json
{"command":"START_PRINT","kwargs":{"path":"/usb/cube.bgcode"}}
```

`command` is a top-level string. `kwargs` is a top-level object and is required
for commands that take arguments. Argument keys are at depth 2. Unknown keys are
ignored. A missing or wrongly typed required argument gives `REJECTED` with
reason `Missing or broken parameters`. Bad JSON gives `Error parsing JSON`. An
unknown command gives `Unknown command`.

| `command` | `kwargs` | Success reply | Notes |
|---|---|---|---|
| `SEND_INFO` | none | `INFO` | full identity and capabilities |
| `SEND_JOB_INFO` | `job_id` (int, 16-bit) | `JOB_INFO` | `REJECTED` if the job is neither current nor one of the last two |
| `SEND_FILE_INFO` | `path` (string) | `FILE_INFO` | file metadata and thumbnail, or a folder listing |
| `SEND_TRANSFER_INFO` | none | `TRANSFER_INFO` | |
| `SEND_STATE_INFO` | none | `STATE_CHANGED` | |
| `PAUSE_PRINT` | none | `FINISHED` | `REJECTED`: `No print to pause` |
| `RESUME_PRINT` | none | `FINISHED` | `REJECTED`: `No paused print to resume` |
| `STOP_PRINT` | none | `FINISHED` | `REJECTED`: `No print to stop` |
| `START_PRINT` | `path` (string) | `JOB_INFO` | `REJECTED`: `Forbidden path`, `File not found`, or the printer's own reason |
| `SET_PRINTER_READY` | none | `STATE_CHANGED` | `REJECTED`: `Can't set ready now` |
| `CANCEL_PRINTER_READY` | none | `FINISHED` | |
| `SET_IDLE` | none | `FINISHED` | `REJECTED`: `Can't set idle now` |
| `DELETE_FILE` | `path` | `FILE_CHANGED` | |
| `DELETE_FOLDER` | `path` | `FILE_CHANGED` | |
| `CREATE_FOLDER` | `path` | `FILE_CHANGED` | |
| `START_INLINE_DOWNLOAD` | `path`, `orig_size`, `team_id`, `hash` | `TRANSFER_INFO` | starts a file download, see section 8. Alias: `START_CONNECT_DOWNLOAD` |
| `STOP_TRANSFER` | none | `FINISHED` | `REJECTED`: `No transfer in progress` |
| `SET_TOKEN` | `token` (string, at most 20 chars) | `FINISHED` | replaces the stored token |
| `DIALOG_ACTION` | `dialog_id` (int), `button` (string) | `FINISHED` | `button` is one of the names in the `buttons` array of the last `STATE_CHANGED` |
| `SET_VALUE` | one of the keys below | `FINISHED` | |
| `CANCEL_OBJECT` / `UNCANCEL_OBJECT` | `id` (int) | `CANCELABLE_CHANGED` | `REJECTED` where the printer cannot cancel objects |
| `RESET_PRINTER` / `RESET` | none | none | the printer resets; a `REJECTED` (`Failed to reset`) comes back only if it did not |

`SET_VALUE` keys (one per command): `hostname` (string), `tools.0.high_flow`
(bool), `tools.0.hardened` (bool), `tools.0.nozzle_diameter` (number). The keys
are literal strings containing dots. Chamber, enclosure and add-on keys exist
only on printers that have that hardware and are not used by the MK4.

All file paths must be under `/usb/`. Other paths get `Forbidden path` (or
`Not allowed outside /usb` for downloads).

Every accepted `G`/`F` and every `J` that starts background work is also
reflected in telemetry: while a background command runs, telemetry carries
`command_id` until it completes.

## 7. Printer to server messages

Every message is one JSON object in a Text frame. There are three kinds,
told apart by one key:

| Contains | Kind |
|---|---|
| `"event"` | event |
| `"transfer"` | file-segment request (section 8) |
| neither | telemetry |

Numbers are plain JSON numbers. Floats use fixed decimals (1 for
temperatures, 2 for axis positions and filament metadata). Strings are UTF-8.
**Key order is not guaranteed by the spec; do not depend on it**, although the
firmware emits keys in the order shown below.

### 7.1 Telemetry

Sent when something changed (at most every 2 s), and otherwise every 15 s idle
or every 5 s when printing or processing a command. A **full** telemetry is
sent when there are changes and at least every 5 minutes. A **reduced**
telemetry omits the temperatures and the tool block.

Always present: `state`. Optional groups:

| Key | Type | When |
|---|---|---|
| `transfer_id` | int | a file transfer is running |
| `transfer_transferred` | int, bytes | with `transfer_id` |
| `transfer_time_remaining` | int, seconds | with `transfer_id` |
| `transfer_progress` | float, percent | with `transfer_id` |
| `job_id` | int | a job exists |
| `time_printing` | int, seconds | a job exists |
| `time_remaining` | int, seconds | a job exists and the estimate is valid |
| `filament_change_in` | int, seconds | a pause or filament change is scheduled |
| `progress` | int, percent | a job exists |
| `temp_bed`, `target_bed` | float | full |
| `speed`, `flow` | int, percent | full |
| `axis_x`, `axis_y` | float, mm | full and no job |
| `axis_z` | float, mm | full |
| `tools` | object | full; see below |
| `command_id` | int | a background command (G-code) is running |
| `dialog_id` | int | a dialog is open |
| `state` | string | always |

`state` is one of `IDLE`, `PRINTING`, `PAUSED`, `FINISHED`, `STOPPED`, `READY`,
`ERROR`, `BUSY`, `ATTENTION`, `UNKNOWN`.

`tools` is an object keyed by tool id. The MK4 has one print head, id `"0"`.
With an MMU3 enabled, the head is `"0"` and the filament slots are `"0.0"` to
`"0.4"`. A disabled tool is `null`.

Print head entry: `type` (`"FFF_PRINT_HEAD"`), `active` (bool), `nozzle_temp`
(float), `nozzle_target_temp` (int, or `null` when the target is 0),
`heatbreak_fan_rpm` (int), `print_fan_rpm` (int), and, with an MMU, `feeder`
`{ "mmu_progress_code": int, "mmu_command_in_progress": "<char>" }` (the second
key is absent when idle).

Slot entry (MMU only): `type` (`"FFF_FEEDER_SLOT"`), `active` (bool),
`consumed_weight` (always `null` on MK4), and, if the build tracks filament,
`odometer_id`, `odometer_e`.

Example, full, printing:

```json
{"job_id":12,"time_printing":340,"time_remaining":1800,"progress":15,
 "temp_bed":60.0,"target_bed":60.0,"speed":100,"flow":100,"axis_z":1.20,
 "tools":{"0":{"type":"FFF_PRINT_HEAD","active":true,"nozzle_temp":215.1,
 "nozzle_target_temp":215,"heatbreak_fan_rpm":5400,"print_fan_rpm":3200}},
 "state":"PRINTING"}
```

### 7.2 Events

Common shape. Keys appear only when set:

| Key | Type | Meaning |
|---|---|---|
| `job_id` | int | current job; **not** sent on `ACCEPTED` or `REJECTED` |
| `reason` | string | human-readable reason, mainly on `REJECTED`/`FAILED` |
| `machine_reason` | string | `TRANSFER_IN_PROGRESS`, `FILE_EXISTS`, `STORAGE_FAILURE`, `NOT_READY`, `NETWORK_FAILURE` |
| `data` | object | event-specific payload |
| `dialog_id` | int | a dialog is open |
| `state` | string | device state, as in telemetry |
| `command_id` | int | the command this answers |
| `transfer_id` | int | the transfer this relates to |
| `event` | string | event type, always present |

Event types:

| `event` | Sent | `data` |
|---|---|---|
| `INFO` | on connect, on config change, on `SEND_INFO` | identity, storages, network, tools (7.3) |
| `STATE_CHANGED` | when the device state or dialog changes | `code`, `title`, `text`, `buttons` (each optional) |
| `JOB_INFO` | job start, on `SEND_JOB_INFO` | `state`, `size`, `m_timestamp`, `display_name`, `start_cmd_id`, `path` |
| `FILE_INFO` | on `SEND_FILE_INFO` | file or folder detail (7.4) |
| `TRANSFER_INFO` | transfer started, on `SEND_TRANSFER_INFO` | transfer progress (7.5) |
| `TRANSFER_STOPPED`, `TRANSFER_ABORTED`, `TRANSFER_FINISHED` | transfer ended | `{"start_cmd_id": n}` when known |
| `FILE_CHANGED` | a file or folder was created or deleted | `new_path` or `old_path`, `file`, `free_space`, `rescan` |
| `CANCELABLE_CHANGED` | object cancel state changed | `objects`: `[{"canceled":bool,"id":n}]` |
| `ACCEPTED` | a `G`/`F` command was queued | none |
| `FINISHED` | a command completed | none |
| `FAILED` | a command failed | none |
| `REJECTED` | a command was refused | none; see `reason` and `machine_reason` |

`STATE_CHANGED.data.code` is a five-digit string (the printer error code).
`buttons` is an array of button names for the open dialog. These are the names
`DIALOG_ACTION.button` accepts.

Events that answer a command carry its `command_id`. Events that start on the
printer's own initiative (a job started at the screen, a transfer finishing)
carry none.

### 7.3 `INFO` data

```json
{"firmware":"8.0.3+17111","printer_type":"1.4.0","sn":"CZPX…","appendix":false,
 "fingerprint":"<50 chars>","transfer_paused":false,"api_key":"<PrusaLink password>",
 "storages":[{"mountpoint":"/usb","type":"USB","read_only":false,"free_space":1234567,"is_sfn":true}],
 "network_info":{"lan_mac":"AA:BB:CC:DD:EE:FF","lan_ipv4":"192.168.1.20",
   "wifi_ssid":"…","wifi_mac":"…","wifi_ipv4":"…","hostname":"mk4"},
 "tools":{"0":{"type":"FFF_PRINT_HEAD",
   "features":{"nozzle_diameter":0.40,"nozzle_hardened":false,"nozzle_high_flow":false}}},
 "tool_count":1}
```

* `api_key` is the printer's **PrusaLink password**. It is omitted when no
  password is set. This lets Starstar learn the credential it currently stores
  by hand.
* `storages` is empty when no USB stick is inserted.
* `wifi_*` keys appear only on printers with Wi-Fi and with the interface up.
  `wifi_ssid` is omitted when empty.
* `tools.<id>` follows "merge" rules on the server side: a `null` removes a
  tool, a missing key keeps the previous value. With an MMU the head carries a
  `feeder` object (`{"type":"MMU","model":"MMU3","base_model":"MMU3","slot_count":5}`)
  and each slot carries `material_package_instance` (or `null`) with the
  filament class, abbreviation, colour (`#rrggbb`) and temperatures.

### 7.4 `FILE_INFO` data

For a **folder**: `children` (array of `{name, display_name, size,
m_timestamp, read_only, type}`), `file_count`, then the common fields below.

For a **file**: for `.gcode`/`.bgcode` files, `preview` (base64 PNG, if the file
has a thumbnail of at least 17x17) and G-code metadata keys that survive the
filter (`filament used [mm]`, `filament used [cm3]`, `layer_height`,
`temperature`, `bed_temperature`, `estimated_print_time`, `max_layer_z`, …; any
other header is passed through as a string), then the common fields:

| Key | Type |
|---|---|
| `size` | int, bytes (omitted for `/usb` itself) |
| `m_timestamp` | int, seconds |
| `read_only` | bool |
| `display_name` | string, the long file name |
| `type` | `PRINT_FILE`, `FIRMWARE`, `FILE` or `FOLDER` |
| `path` | string, short (8.3) path on the printer |

`FILE_INFO` for a file still being downloaded carries `read_only: true` and no
preview or metadata until the download completes.

### 7.5 `TRANSFER_INFO` data

With a transfer: `size`, `transferred`, `progress` (percent), `time_remaining`,
`time_transferring`, `path`, `start_cmd_id`, `type`. `type` is `FROM_CONNECT`
(started by `START_INLINE_DOWNLOAD`) or `FROM_CLIENT` (uploaded through
PrusaLink). Without one: `{"type":"NO_TRANSFER"}`.

## 8. File download (inline)

This is how the server hands a G-code file to the printer over the same
WebSocket. The printer pulls; the server answers.

1. Server sends a `J` message, command `START_INLINE_DOWNLOAD`:

   ```json
   {"command":"START_INLINE_DOWNLOAD","kwargs":{"path":"/usb/cube.bgcode","orig_size":84213,"team_id":1,"hash":"abc123"}}
   ```

   `path` must be under `/usb/`, with a printable extension (`.gcode`,
   `.bgcode`, …) or `.bbf`. `orig_size` is the exact file size in bytes.
   `team_id` (64-bit unsigned) and `hash` (a string, at most 28 characters) are
   opaque to the printer and echoed back in the first segment request. Starstar
   can use them for its own file ids.

2. Printer replies `TRANSFER_INFO` (or `REJECTED` with `machine_reason`
   `TRANSFER_IN_PROGRESS`, `FILE_EXISTS` or `STORAGE_FAILURE`).

3. Printer asks for a segment with a Text frame:

   ```json
   {"transfer":"inline","hash":"abc123","team_id":1,"transfer_id":7,"chunk":4096,"file_id":2882400001,"start":0,"end":262143}
   ```

   * `hash`, `team_id` and `transfer_id` appear **only in the first request**
     of a download.
   * `file_id` is a random 32-bit number chosen by the printer for this download.
   * `start` and `end` are byte offsets, **both inclusive**. A segment spans at
     most 262144 bytes (512 x 512). After a segment completes, the printer asks
     for the next one, until `end` equals `orig_size - 1`.
   * `chunk` is 4096: send data in messages of at most that many bytes.

4. Server answers with one or more `T` messages:

   ```
   'T' + <file_id as 8 hex digits> + <raw bytes>
   ```

   The 8 hex digits are the `file_id` from the request, **not** the command id
   of the start command. The bytes of all `T` messages for a segment, in order,
   must total exactly `end - start + 1`. The printer writes them as they come.

   * More bytes than the segment allows, a different `file_id`, or an **empty**
     payload fails the transfer. An empty payload is the way for the server to
     report an error.
   * A storage error on the printer fails the transfer too.

5. When all bytes are in, the printer sends `TRANSFER_FINISHED`. If it fails it
   sends `TRANSFER_ABORTED` with `machine_reason` `STORAGE_FAILURE` or
   `NETWORK_FAILURE`. `STOP_TRANSFER` ends it early (`TRANSFER_STOPPED`).

If the WebSocket drops mid-transfer, the printer resets the transfer state on
reconnect. The server should treat any open segment as lost.

## 9. Legacy HTTP mode (not used by MK4)

Compiled in only when the printer build has no WebSocket. Documented because
the same JSON bodies are used.

| Request | Body | Notes |
|---|---|---|
| `POST /p/telemetry` | telemetry JSON | headers as in 1.1 |
| `POST /p/events` | event JSON | headers as in 1.1 |

Responses:

| Status | Meaning |
|---|---|
| `204` | nothing to say |
| `200` | a command follows. Header `Command-Id` (decimal) is required. `Content-Type: application/json` is a `J` command body; `text/gcode` is a G-code body. Body at most 512 bytes. |
| `400` | request refused fast, event dropped |
| `401`, `403` | authentication error |
| `408`, `429`, `503`, `504` | temporary; the printer retries later |
| other | refused; event dropped |

A `200` without `Command-Id` is thrown away and the connection reset. The
encrypted download command (`START_ENCRYPTED_DOWNLOAD`) exists only in this mode.

## 10. Unverified

These are read from code, not observed on hardware, and need a live check:

* The exact list of fields a real MK4 sends in `INFO` and telemetry.
* How the printer treats a server that never sends `Sec-WebSocket-Protocol`
  correctly (the code says it disconnects).
* Behaviour on very long host names: the INI accepts up to 35 characters, but
  the value stored in EEPROM is 20 characters after compression of known Prusa
  suffixes. See [`provisioning.md`](provisioning.md).
* Whether an MK4S or MK3.9 reports a different `printer_type` value.
