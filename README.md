# starstar
A 3D printer mangment system

See the [documentation index](docs/README.md).

## Overview

starstar manages Prusa MK4 and MINI printers through PrusaLink. It has:

- an **API** (Rust, `starstar-api`) with built-in users, roles (viewer, operator, admin) and an OAuth 2.1 server;
- a **web UI** (Nuxt, in `web/`) served by the API. Each print file has a details page with the preview image the printer shows (`GET /api/printers/{name}/thumbnails/{storage}/{path}`);
- a **CLI** (`starstar`) for printers, jobs, files, cameras and firmware;
- a **desktop preview** (`starstar-gui`) for local STL and STEP models;
- an **MCP endpoint** at `/mcp` for AI agents;
- an **agent skill** that teaches agents to use the CLI.
- a **print library** for storing, browsing, and downloading sliced files and their previews.

## Running with Compose (recommended for local development)

[`compose.yaml`](compose.yaml) runs PostgreSQL 17 and the API + generated web UI together on loopback (`127.0.0.1:8080`, PostgreSQL on `127.0.0.1:54329`). The credentials and plain HTTP settings in `compose.yaml` are for local development only.

```sh
docker compose up --build -d        # or: podman compose up --build -d
docker compose logs -f app          # prints the one-time setup code on first start
docker compose down                 # stop services, keeping database and library volumes
docker compose down -v              # stop services and wipe the local database and library
```

Keep a single API replica: pending OAuth authorization requests, rate limiters, and the setup code include in-memory state.

## Running the API and web UI on the host

Start PostgreSQL (for example via Compose), build the web UI, and point `STARSTAR_DATABASE_URL` at PostgreSQL. On startup, the API runs versioned migrations in `schema_migrations` under a schema-scoped advisory lock and refuses to start if the database schema is newer than the binary.

```sh
docker compose up -d db             # or: podman compose up -d db
(cd web && npm ci && npx nuxt generate)
STARSTAR_DATABASE_URL=postgres://starstar:starstar-dev@127.0.0.1:54329/starstar cargo run -p starstar-api
```

Required and useful settings:

- `STARSTAR_DATABASE_URL`: PostgreSQL connection URL (`postgres://...` or `postgresql://...`, required).
- `STARSTAR_DB_MAX_CONNECTIONS`: connection pool limit (default `10`, range `1..=100`).
- `STARSTAR_DB_CONNECT_TIMEOUT_SECS`: startup connection retry budget in seconds (default `30`).
- `STARSTAR_BIND`: listen address (default `127.0.0.1:8080`).
- `STARSTAR_PUBLIC_URL`: client-facing origin for OAuth and MCP (default `http://127.0.0.1:8080`).
- `STARSTAR_ALLOW_INSECURE_HTTP=1`: allow binding a non-loopback address with an `http://` public URL (for example inside a container or on a LAN).
- `STARSTAR_WEB_DIR`: directory holding the generated UI (default `web/.output/public`).
- `STARSTAR_LIBRARY_DIR`: writable library storage directory (default `library`, relative to the working directory).
- `STARSTAR_SETUP_TOKEN`: optional fixed first-admin setup code (at least 16 characters).

### Running tests

Rust integration tests use isolated temporary PostgreSQL schemas (`starstar_test_*`, cleaned up automatically) against `STARSTAR_TEST_DATABASE_URL`, defaulting to `postgres://starstar:starstar-dev@127.0.0.1:54329/starstar`:

```sh
docker compose up -d db             # or: podman compose up -d db
cargo test --workspace
```

### First admin

With no users, the API prints a setup code at startup (or uses `STARSTAR_SETUP_TOKEN`). Create the first admin at `<public_url>/setup` in the browser, or:

```sh
cargo run -q -p starstar-cli -- setup --username admin
```

## CLI

```sh
cargo install --path crates/cli --locked   # installs `starstar`
starstar login --role admin                # opens a browser; add --no-browser on a headless machine
starstar printer add mk4 --kind mk4 --host 192.168.1.201 --username maker
starstar printer status mk4
starstar job show mk4 --json
starstar files upload mk4 usb/ prints/cube-12mm/cube-12mm.MK4.bgcode
```

`login` defaults to the operator role, which cannot register printers; use `--role admin` for `printer add` and other admin commands, and plain `starstar login` for day-to-day printing. Point the CLI elsewhere with `--api-url` or `STARSTAR_API_URL`. For scripts, set `STARSTAR_TOKEN`. `printer add` prompts for the PrusaLink password, or reads it with `--password-stdin`; the API checks it can reach the printer before saving it. Run `starstar --help` for every command.

## Desktop model preview

```sh
cargo run --locked -p starstar-gui -- prints/cube-12mm/cube-12mm.step
cargo install --path crates/gui --locked
starstar-gui path/to/model.stl
starstar-gui --skill  # prints the usage skill for agents
```

Left-drag to orbit, middle-drag to pan, and scroll or pinch to zoom. With the preview focused, use the
arrow keys to orbit and **+** or **−** to zoom. **Reset view** fits and recenters
the model. Saving the file refreshes the preview and keeps the current angle
and zoom. If a reload fails, the last good preview stays visible. The viewer
runs locally without a starstar server or sign-in.
It supports binary and ASCII STL and STEP parts and assemblies (`.step` or
`.stp`), including KiCad PCB exports. STEP previews use component placements
and embedded surface colors when present. If a STEP face still cannot be drawn
after a tolerance-based repair attempt, the viewer shows the remaining geometry
with an **Incomplete STEP preview** notice.

### Edit a two-part model

From the repository root, generate the example and open it in the editor.

```sh
uv run crates/gui/examples/bracket.py
cargo run --locked -p starstar-gui -- crates/gui/examples/bracket.step
```

In **Objects**, hide the base or select the post and change its color, opacity, or wireframe display. Appearance changes apply to the current view.

To move the post, open the suggested Python source and expand **Transform** for the post. Use the variable `post`, enter a translation in millimeters, and click **Insert transform in Python**. Review the generated statement and click **Save and rebuild**. The example exports both STEP and STL and the editor refreshes the open model. You can also edit dimensions and other Python code directly.

For your own generator, enter its path in **Python source path**. To use the transform controls, place `# starstar-edit` after the CadQuery variable is defined and before using it in an assembly or export. Select the variable that constructs the desired object. Changes to a shared variable affect every occurrence built from it. **Save and rebuild** runs the selected script with your user permissions.

On Linux, install the desktop entry and SVG icon once so the window manager
can show the Starstar icon for running previews.

```sh
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
app_id=io.github.hatchertechnology.starstar
install -Dm644 crates/gui/src/assets/starstar.svg "$data_dir/icons/hicolor/scalable/apps/$app_id.svg"
install -Dm644 crates/gui/src/assets/"$app_id.desktop" "$data_dir/applications/$app_id.desktop"
```

## MCP

```sh
claude mcp add --transport http starstar <public_url>/mcp
```

Authenticate in the client; it opens a browser for sign-in. Tools are listed per role. See [the tool list](skills/starstar/references/mcp.md).

## Agent skill

```sh
npx skills add hatchertechnology/starstar
```

The skill at [`skills/starstar`](skills/starstar/SKILL.md) covers the CLI, the model, slice and print loop, monitoring, and the safety rules agents follow (agents get the operator role, not admin).

## Test print

[`prints/cube-12mm`](prints/cube-12mm/README.md) is a 12 mm test cube, already sliced for the MK4, MK4S and MINI (about 9 minutes on an MK4). Nothing in it has been sent to a printer.

## Deploying to Thor (k3s)

[`deploy/thor/`](deploy/thor/README.md) contains the Kustomize manifests and [runbook](deploy/thor/README.md) for a dedicated namespace, CloudNativePG database, API, tailnet-only Tailscale Ingress, and default-deny NetworkPolicies. Follow the staged deployment and preflight in the runbook. Never use `--prune` or `kubectl delete -k`: deleting the database Cluster deletes its data, and off-node backups are not configured.

## Deploying behind a proxy

The API rate-limits sign-ins by client IP. It takes that IP from the socket peer, and from `X-Forwarded-For` only when the peer is in `STARSTAR_TRUSTED_PROXIES`. When `STARSTAR_BIND` is a loopback address (the default) and the variable is unset, `127.0.0.1/32` and `::1/128` are trusted. On any other bind address nothing is trusted by default. The effective list is printed at startup.

Every trusted hop must **overwrite or append** the real client address to `X-Forwarded-For`. The API believes the rightmost entry that is not a trusted proxy. For nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:8080;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

Caddy and Traefik do this by default. Do not use TCP-level forwarders (`socat`, `ssh -L`/`-R`, `stunnel`, HAProxy `mode tcp`, `kubectl port-forward`, `tailscale serve --tcp`) with the loopback default. They add no header, so every client appears as `127.0.0.1` and shares one rate-limit key. A hop that passes a client's own `X-Forwarded-For` through unchanged lets that client choose its key. The API logs a warning once when a loopback peer sends no `X-Forwarded-For`.

As a backstop, failed sign-ins are also limited per username (20 per 15 minutes) whatever the client IP. A persistent attacker who knows a username can therefore keep that account locked for as long as they keep failing, in 15-minute windows, which is the price of bounding password guessing when the client address cannot be trusted.
