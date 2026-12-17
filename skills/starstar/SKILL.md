---
name: starstar
description: Use when the user wants to 3D print something, slice a local model with PrusaSlicer, send a sliced file (G-code, .bgcode) to a printer or over PrusaLink, or check printer status, the current print job, file transfers, storage or cameras on Prusa MK4 or MINI printers managed by starstar. Also use for the starstar CLI or MCP server, for signing in to starstar, and for previewing local STL or STEP models.
---

# starstar: control Prusa printers

starstar is a server plus a CLI (`starstar`) that drives Prusa MK4 and MINI printers through PrusaLink. This skill is how an agent uses the CLI (or the MCP server) to upload G-code, start prints and watch them. Nothing here talks to a printer directly; every call goes through the starstar API.

## Safety rules

Printers heat and move. A wrong command wastes filament or damages hardware.

- **Printer not idle:** if the printer is not idle (printing, paused, or waiting for the user), stop. Never stop or pause another job to make room, never add `--yes`, and do not upload with `--print`. Report the state and ask the user.
- Before uploading or printing, run `starstar printer status <name> --json` and `starstar job show <name> --json`. Only continue if the printer is idle (not printing, paused, or waiting for the user) and the right printer name is confirmed.
- A print starts only when the user said to print it **and** either named the printer or `starstar printer list` shows exactly one printer. Uploading without `--print` is the safe default; ask before `files print` or `--print`. If the printer is idle but you cannot ask (no terminal, unattended), upload without `--print` and tell the user the file is waiting.
- Never pass `--yes` to `job stop`, `files rm`, `printer remove`, `part rm`, `user remove` or `update apply` unless the user told you to do that exact action. Without a terminal these commands fail with exit code 5 until `--yes` is given; that failure is the safety net, so do not "fix" it by adding the flag.
- Never use `files rm --force` (it deletes a non-empty folder and everything in it) without explicit instruction.
- Agents sign in as **operator**, never admin. `login` defaults to `--role operator`; leave it. Admin is for registering printers, deleting files, camera settings, firmware and users, which the user does themselves.
- Slice for the right printer: an MK4 file will not run on an MK4S (it checks the model and nozzle), and the MINI needs its own file. starstar cannot tell an MK4 from an MK4S: `printer info` shows `kind: mk4` for both. Ask the user which one it is, or rely on their printer naming convention (for example a name or hostname that says MK4S). `starstar slice --printer mk4s` (or `mk4`, `mini`) selects the matching PrusaSlicer profile.
- Do not guess printer names. Run `starstar printer list`.

## Install the CLI

```sh
cargo install --git https://github.com/OpenHATOS/starstar starstar-cli --locked
# or, from a checkout:
cargo install --path crates/cli --locked
```

The binary is `starstar`. Point it at the server with `--api-url` or `STARSTAR_API_URL` (default `http://starstar`). `starstar status` checks the API is reachable.

## Preview a local model

Run `starstar-gui <MODEL>` to open an STL, STEP part, or STEP assembly on the desktop. Install it
with `cargo install --path crates/gui --locked` from a checkout. Drag in the preview
to orbit and scroll or pinch to zoom. **Reset view** fits and recenters the model.
Saving the file refreshes the preview and keeps the current angle and zoom.
An **Incomplete STEP preview** notice identifies a preview with skipped faces.
The preview works without a server or sign-in. Run `starstar-gui --help` for
command syntax or `starstar-gui --skill` for the viewer’s agent instructions.
On Linux, see the project's [desktop installation instructions](https://github.com/OpenHATOS/starstar#desktop-model-preview) to register its icon.

## Slice a model

`starstar slice` runs PrusaSlicer locally and adds preview thumbnails. It needs no
server and no sign-in. Install PrusaSlicer or the Flatpak
`com.prusa3d.PrusaSlicer` first.

```sh
starstar slice prints/cube-12mm/cube-12mm.stl --printer mk4
starstar slice model.step --printer mk4s --print '0.20mm SPEED @MK4IS 0.4' --filament 'Prusament PLA @PGIS'
starstar slice model.stl --printer mini --ascii
starstar slice model.stl --printer mk4 --upload cube --setup default
starstar slice profiles --printer mk4
```

`--printer` takes an alias or a full PrusaSlicer printer profile name:

| Alias | Printer profile |
|---|---|
| `mk4` | `Original Prusa MK4 Input Shaper 0.4 nozzle` |
| `mk4s` | `Original Prusa MK4S HF0.4 nozzle` |
| `mini` | `Original Prusa MINI & MINI+ Input Shaper` |

Without `--print` or `--filament`, starstar uses the printer's first compatible
print profile and first filament. Use `starstar slice profiles --printer <name>`
to list the names; add `--json` to parse them. The output goes next to the model
with the same name and `.bgcode` (`.gcode` with `--ascii`); `-o` chooses another
path. An existing file is kept unless `--force` is given. `--set KEY=VALUE`
passes extra PrusaSlicer settings and may be repeated.

Thumbnails are rendered from the model and inserted unless `--no-thumbnails` is
given or the model is a `.3mf` project. The summary line reports the profiles,
PrusaSlicer version, estimated time, filament mass and thumbnail count.

`--upload <PART>` sends the finished file to a part as a `slice` file after it is
written; it needs `--setup <NAME>`. `--setup-rev <N>` picks a setup revision,
`--profile <P>` sets the slice profile label, and `--replace` replaces a file of
the same name. The uploaded file uses the output file name. The summary then
also reports the uploaded (or existing) file and its ID. The command needs the
server and a sign-in only when `--upload` is given. Upload errors fail the run.

PrusaSlicer is found with `--prusaslicer`, then `STARSTAR_PRUSASLICER`, then
`prusa-slicer` on `PATH`, then Flatpak. Profiles are copied from the standard
Flatpak or local PrusaSlicer directory into a work directory under
`~/.cache/starstar/slice/` (or `$XDG_CACHE_HOME/starstar/slice/`), which is
removed after the run. Because the Flatpak has a private `/tmp`, starstar passes
`--filesystem` for the work directory and the model directory. If the profiles
are missing, open PrusaSlicer's Configuration Wizard once or pass `--datadir`.

## Sign in

```sh
starstar login               # opens a browser, signs in as operator
starstar login --no-browser  # prints a URL; paste back the code it shows
starstar whoami
```

Use `--no-browser` on a headless machine or when you cannot open a browser; ask the user to open the URL and paste the code. For unattended use, set `STARSTAR_TOKEN` to a bearer token; it is used as-is and never refreshed. `starstar logout` revokes the sign-in. On a fresh server, the admin runs `starstar setup --username <name>` with the setup code the API printed.

## Pair a printer that pushes to Starstar

A printer on firmware 8.0.3 and later can connect out to starstar instead of being polled (the Connect menu on the printer). Pairing is an admin action: the printer shows a code after **Register**, and the admin claims it. In the web dashboard, select **Add Connect printer**, enter a name and scan the printer's QR code or enter the displayed code. Camera access requires HTTPS or localhost; the code can always be entered manually.

```sh
starstar printer claim ABC23456 --name office-mk4   # creates the printer record when it does not exist yet
starstar printer list
```

Without the printer screen, Starstar can instead mint a token for an INI file. This needs the printer's full 50-character fingerprint, which the printer shows in its Connect information; a wrong fingerprint means the printer cannot authenticate.

```sh
starstar printer connect-config office-mk4 --fingerprint <50 characters>
```

Save the printed INI as `prusa_printer_settings.ini` on a USB stick, load it from the printer's Connect menu, then enable Connect. The host must fit the printer's 20-character limit.

The printer collects its token on its next poll (five seconds). Codes expire after 15 minutes; a second claim of the same code fails. Registration attempts are limited per fingerprint and source IP; behind a reverse proxy, the source is the proxy's IP. Connect supports `printer info`, `printer status`, `printer storage`, `job show`, job pause/resume/stop/continue, `transfer show` and `cancel`, file listing, details, previews and deletion, `files upload`, and `files print`. `job continue` succeeds only if the printer's current dialog offers the exact `Continue` button. Forced folder deletion proceeds item by item and can leave a partially deleted folder if a command fails. The API version and a transfer's `to_print` value are unknown for Connect printers and are returned as null. If current telemetry or job information has not arrived, the API reports the printer unavailable rather than assuming it is idle. Protocol and provisioning detail: `docs/printer-connect/` in a checkout.

## Print loop: model → slice → upload

1. Model with the `cad-skills:cadquery` skill (or have the user supply STL/STEP).
2. Slice with `starstar slice <MODEL> --printer <mk4|mk4s|mini>` (or the `cad-skills:prusaslicer` skill) to binary G-code (`.bgcode`) for the target printer, with the right filament profile. Upload and print with `starstar files upload`, never the skill's PrusaLink/curl step, which bypasses starstar's roles and audit.
3. Check the printer is idle (safety rules above).
4. Upload:

```sh
starstar files upload mk4 usb/ prints/cube-12mm/cube-12mm.MK4.bgcode
```

5. Show the user the file, estimate and printer, get a go-ahead, then print it:

```sh
starstar files print mk4 usb/cube-12mm.MK4.bgcode
# or upload and start in one step:
starstar files upload mk4 usb/ cube.bgcode --print
```

`--overwrite` replaces a file of the same name. `<remote>` is `<storage>/<path>`; list storages with `starstar printer storage <name>`.

**First test print:** `prints/cube-12mm/` in a starstar checkout (https://github.com/OpenHATOS/starstar/tree/main/prints/cube-12mm) has a 12 mm cube sliced for the MK4 (`cube-12mm.MK4.bgcode`), MK4S and MINI (`cube-12mm.MINI.bgcode`) with Prusament PLA at 0.20 mm: about 9 minutes on an MK4. Use the file matching the printer.

## Monitor

```sh
starstar printer status mk4 --json   # state and temperatures
starstar job show mk4 --json         # progress, time left, file
starstar camera snap mk4 -o /tmp/mk4.jpg   # latest camera picture
starstar transfer show mk4           # upload in progress
```

Poll `job show --json` every minute or so, not in a tight loop. `job pause`, `job resume`, `job continue` (after a filament change) and `transfer cancel` (aborts an upload) are operator actions; use them only when the user asks. `job stop` cancels the print and needs the user's go-ahead.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | API unreachable, user said no, or other API error (including 409 conflicts) |
| 2 | bad arguments |
| 3 | not signed in, or sign-in expired: run `starstar login` |
| 4 | role too low (403): ask the user, do not try to escalate |
| 5 | destructive command needs `--yes` and there is no terminal |

`--json` makes results and errors machine-readable; use it when parsing. `starstar slice` uses the same codes: 1 when PrusaSlicer fails or writes no file, 2 for a bad `--set`, model or output, and 0 on success.

## Use MCP instead

If the agent supports MCP, connect the server rather than the CLI:

```sh
claude mcp add --transport http starstar http://starstar/mcp
```

The OAuth sign-in happens in the browser; tools are listed per role. See [references/mcp.md](references/mcp.md). The same safety rules apply: `start_print`, `stop_job`, `delete_file`, `remove_printer` and `apply_update` need the user's go-ahead, and `pause_job`, `resume_job`, `cancel_transfer` only when asked.

## Reference

Every command and flag: [references/commands.md](references/commands.md).

## Parts

A part has model revisions for its design files. Each part can have setups (plates), each with setup revisions built from a model revision; setup revisions contain slices. Use `part_list` to search, `part_info` for the whole tree, and `part_match` to check registered printers. Upload parts and files through the CLI or web only.

Matching uses the chosen setup, or the part's default, and its latest setup revision. If that revision is behind the latest model revision, automatic matching is blocked until a new setup revision is built from the part's latest model revision. Otherwise matching selects a current slice for the printer family, nozzle and selected profile (or the setup's default profile). When no default profile exists and multiple profiles are available, choose a profile. A printer with no matching slice is blocked. A slice in a setup revision other than the latest is shown as “from rN” (using that revision’s number); a non-null `superseded_by` means it is replaced.

Use `starstar part` to manage parts and files. To print, use `starstar files upload` / `starstar files print` (or MCP `upload_file` / `start_print`).

## Native Slicing (`starstar-slicer`)

- `starstar slice` uses the native `starstar-slicer` engine by default (`select_slicer_engine`).
- Jobs with `support_material = true` and `support_material_style = organic` automatically route to the `PrusaSlicer` fallback (`prusaslicer-fallback`).
