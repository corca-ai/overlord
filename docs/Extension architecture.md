Architecture specification for splitting Overlord into a minimal core kernel and well-defined extension points optimized for high performance, low battery usage, small core size, easy extensibility, and design simplicity.

## Design principles

- **Performance & battery first**: Preserve demand-only execution (zero background work when idle), single-binary speed, and Vite lazy-loaded frontend chunks; never put high-frequency hot paths behind subprocess IPC.
- **Small, agnostic core**: Core knows only `tmux` panes, Tailscale peers, loopback security guards, synced settings, the abstract `Observation` model, and generic extension contracts — never specific agent, quota, previewer, or IME names.
- **Performance-driven execution boundary**: Hot paths (session scans, live `tmux -C` streaming, terminal rendering) run in-process via Rust traits or lazy Svelte components; cold paths (quotas, notifications, custom previewers, low-frequency external agents) support drop-in runtime extensions.
- **Single-binary built-ins, identical contracts**: Built-in extensions are statically linked into the single release binary via Cargo features, while the external runtime runner implements the exact same core traits.
- **Zero new config formats**: Use JSON (`extension.json`, `extensions.json`, `ext-secrets.json`) across manifests, config, and stdio payloads — reusing `serde_json` with zero extra crates.

## Core vs. extension boundary

### Core kernel (`crates/overlord-core` + UI shell)

- **Transport & security**: Loopback HTTP server, `Host`/`Origin`/`Sec-Fetch-Site`/`X-Overlord` guards ([SECURITY.md](../SECURITY.md)), peer discovery, `GET /api/capabilities` advertisement, synced settings, and `seen` state.
- **Terminal & multiplexer**: `tmux` pane listing/control, demand-only `tmux -C` SSE streaming, viewer-owned PTY sizing/restore, and thin OS-neutral boundaries (`ProcessInspector`, `MetricCollector`, macOS and Linux implementations).
- **Extension host**: Compile-time trait registries, demand-gated stateless CLI runner + file-state drop reader (`~/.overlord/ext-state/`), `extensions.json` + `ext-secrets.json` (`0600`) config loader, live reload (`POST /api/ext/reload`), CSP-sandboxed `/ext/<id>/` static/iframe handler, shared `/ext/theme.css` OKLCH tokens, and CLI helpers (`overlord ext list|check|add|remove|enable|disable`).
- **UI shell**: Multi-host `PaneTree`, 3-stage sidebar / mobile rail, live `ghostty-web` terminal surface, History API routing, and lazy UI slots (`HeaderBar`, `MachineStats`, `PaneBadge`, `SidePanel`, `InputDock`).

### Core extension points

**Backend (4 Rust traits / runtime contracts + 1 platform boundary)**

- `AgentAdapter`: `match_process(pane, proc_tree) -> bool` + `observe(pane, ctx) -> Observation`. Core owns the abstract `Observation` model (`agent_id`, `state`, `task`, `activity`, `latest_request`/`latest_response`, `pending_questions`), sorting, `seen` sync, favicon/highlights, timers, and transition events.
  - Built-in hot-path adapters run in-process.
  - External adapters choose either **file-state drop** (`~/.overlord/ext-state/<id>/<pane>.json`, ideal for agents with hooks using `$TMUX_PANE`; with a `process_match` the file counts for as long as the program runs, without one for 5 minutes after it was written; `state_at` defaults to when the state was first seen, so an adapter that asks twice in a row has to give it) or **declarative `process_match` + demand-gated stateless CLI** (minimum `poll_ms >= 5000`, invoked only while matched and viewed).
- `QuotaProvider` (cold compile-in trait or stateless CLI): `collect(env) -> Option<QuotaAccount>`. Core owns 10-minute + reset-expiry refresh scheduling, failure retention, and peer relay.
- `Notifier` (cold compile-in trait or stateless CLI): `notify(event: StateTransition)` on `working -> idle` / `-> needs_you` / `-> error`.
- `MetricCollector` (hot compile-in trait): `sample() -> Vec<MetricSeries>`. Core owns demand-gated polling and 1-hour rolling buckets.
- *(Platform boundary)* `ProcessInspector`: OS-neutral process tree/cwd/argv/FD boundary (macOS `libproc`/`sysctl` and Linux `/proc`).

**Frontend (5 UI slots & registries)**

- `PaneBadge`: Declarative `{ agent_id, label, icon_svg, accent_color }` (advertised via `/api/capabilities`) rendered in pane rows and the mobile rail.
- `HeaderBar`: Lazy Svelte slot at the top of the sidebar (used by `QuotaBar`).
- `MachineStats`: Lazy Svelte slot on each host header (used by `Spark` metrics).
- `SidePanel` / `Previewer`: Lazy Svelte component or CSP-sandboxed `/ext/<id>/` iframe (`canHandle(target) -> bool` covering file globs/patterns + `render`) in the desktop right split panel or mobile overlay.
- `InputDock`: Single lazy Svelte slot below the terminal (unloaded on desktop, falls back to OS keyboard when disabled).

### Built-in extensions

| Axis | Execution model | Built-in extensions |
| :--- | :--- | :--- |
| **Agent Adapter** | Hot (compile-in) | `claude`, `codex`, `agy`, `pi` |
| **Quota Provider** | Cold (compile-in) | `claude`, `codex`, `google`, `opencode-go` |
| **Notifier** | Cold (compile-in) | `web-push` |
| **Host Telemetry** | Hot (compile-in) | `host-metrics` (`macos` / `linux`) |
| **Workspace & Previewer** | Lazy Svelte (`SidePanel` / `Previewer`) | `file-drawer`, `codemirror`, `markdown`, `html-inspector`, `media` |
| **Virtual Keyboard** | Lazy Svelte (`InputDock`) | `vkb-qwerty-hangul` *(exposes its own sub-extension points: `ImeComposer`, `ArcAction` — unknown to core)* |

## Runtime extension protocol

- **Drop-in manifest**: `~/.config/overlord/extensions/<id>/extension.json` requires `api_version: 1`, `id`, `kind` (`quota`, `notifier`, `agent`, `previewer`), `command` (or `entry` for iframe previewers), `timeout_ms`, optional `description`, `requires` (e.g. `["jq", "python3"]` checked in `PATH` before enabling), UI metadata (SVG icon, file globs), and optional flat config fields (`bool`, `string`, `number`, with optional `secret: true`). A glob that does not begin with `/` is matched against the end of a file's path; a config value that is set to `null` is removed, and `command` no longer gets it.
- **Opt-in activation & live reload**: Newly discovered external extensions default to `enabled: false` until the user reviews `description`/`kind`/`command` and enables them via `SettingsModal` or `overlord ext enable <id>` (built-ins default to `enabled: true`). `POST /api/ext/reload` (Settings Reload button), which `overlord ext` and edits to `extensions.json` need too, and any change in Settings reload external extensions without restarting the daemon or dropping live `tmux` SSE streams.
- **Install & multi-host distribution**: `overlord ext add <path|git-url>` copies/clones into `~/.config/overlord/extensions/<id>` and runs **static validation only** (manifest schema, `api_version`, `requires`, executable bit) without executing `command`; the user then explicitly runs `overlord ext check <id>` or enables it. `overlord ext remove <id>` cleans it up. `scripts/deploy.sh --extensions` optionally mirrors `~/.config/overlord/extensions/` across peers; because secrets live separately in `~/.overlord/ext-secrets.json`, secrets can never leak during mirroring.
- **One protocol (stateless CLI + file drop)**: No long-running sidecar supervisor in core.
  - Cold-path invocations (`quota`, `notifier`, low-frequency `agent`) run `command` on demand with one JSON object on `stdin` (including resolved config) and read one JSON object on `stdout`.
  - Hook-driven external agents write atomic JSON snapshots to `~/.overlord/ext-state/<id>/<pane>.json`, read in-process during normal scans.
- **Two real security boundaries**:
  1. **Backend**: Hard execution timeout, stdout byte cap, demand-only invocation, and physical secret separation (`~/.overlord/ext-secrets.json` at `0600`, never exposed in `/api/capabilities` — only `configured: true/false`, excluded from cross-host sync, password-masked in UI).
  2. **Frontend**: Declarative OKLCH rendering for badges/quotas; custom previewers run inside CSP-sandboxed `/ext/<id>/` iframes. On iframe `ready`, core injects validated `{ path, content, mime }` via `postMessage` and exposes `/ext/theme.css` (OKLCH CSS variables) plus an allowlisted `postMessage` bridge (`copy`, `open-file`, `resize`).
- **Multi-host P2P**: Each host advertises its active extensions and UI metadata via `GET /api/capabilities`; the browser merges per-host capabilities naturally when Macs have different extensions installed.
- **Diagnostics & Settings UI**: `~/.config/overlord/extensions.json` controls per-extension enable/disable (including built-ins) and non-secret flat config values. `SettingsModal` renders on/off toggles, flat fields, and the last runtime error (if any); `overlord ext list` and `overlord ext check <id>` provide instant CLI inspection and dry-run output.

## Starter examples

**1. Shell `Notifier` (`~/.config/overlord/extensions/ntfy/`)**

```json
{
  "api_version": 1,
  "id": "ntfy",
  "kind": "notifier",
  "description": "Send turn-completion alerts via ntfy",
  "command": "./notify.sh",
  "timeout_ms": 5000,
  "requires": ["jq", "curl"],
  "config": { "topic_url": { "type": "string", "secret": true } }
}
```

```sh
#!/bin/sh
# notify.sh — stdin: {"event":"idle","agent":"claude","pane":"%0","config":{"topic_url":"..."}}
jq -r '"\(.config.topic_url)\t\(.agent) (\(.pane)): \(.event)"' \
  | while IFS="$(printf '\t')" read -r url msg; do curl -fsS -d "$msg" "$url"; done
```

**2. Python `QuotaProvider` (`~/.config/overlord/extensions/custom-quota/`)**

```json
{
  "api_version": 1,
  "id": "custom-quota",
  "kind": "quota",
  "command": "python3 ./collect.py",
  "timeout_ms": 8000,
  "requires": ["python3"]
}
```

```python
import json, time
print(json.dumps({
  "id": "claude:work", "provider": "claude", "updated_at": int(time.time() * 1000),
  "windows": [{"label": "5h", "remaining": 82.0, "resets_at": int(time.time()) + 3600}],
}))
```

`provider` is one of `codex`, `claude`, `google`, and `go`, which are what the quota bar shows.

**3. Single-file HTML `Previewer` (`~/.config/overlord/extensions/csv-view/`)**

```json
{
  "api_version": 1,
  "id": "csv-view",
  "kind": "previewer",
  "entry": "index.html",
  "globs": ["*.csv"]
}
```

```html
<!doctype html>
<link rel="stylesheet" href="/ext/theme.css">
<table id="t"></table>
<script>
  addEventListener('message', ({ data }) => {
    if (data.type !== 'init') return;
    t.replaceChildren(...data.content.trim().split('\n').map(row => {
      const tr = document.createElement('tr');
      for (const cell of row.split(',')) {
        const td = document.createElement('td');
        td.textContent = cell;
        tr.append(td);
      }
      return tr;
    }));
  });
  parent.postMessage({ type: 'ready' }, '*');
</script>
```

## Repository layout

- `crates/overlord-core/`: Minimal kernel, OS traits, extension traits, and external runtime runner. Rust compiler enforces that core can never import `extensions/`.
- `extensions/<name>/`: Vertical slice per built-in extension (`mod.rs`, optional `ui.ts`/`*.svelte`, `extension.json`).
- Root binary crate: Wires `extensions/<name>/` via Cargo features; Vite code-splits `InputDock` and `SidePanel` extensions via dynamic `import()` so desktop skips VKB and mobile loads editors on demand.
- See [Architecture.md](Architecture.md) for the current module map and [Coding standard.md](<Coding standard.md>) for quality gates.

## Migration sequence (strangler pattern)

1. Extract `crates/overlord-core` traits (`QuotaProvider`, `Notifier`, `AgentAdapter`, `ProcessInspector`) without changing runtime behavior.
2. Migrate **Quota Provider** + stateless CLI runner + `overlord ext list|check|add|remove|enable|disable` (validates `extension.json` and `extensions.json`).
3. Migrate **Notifier** (`web-push`) + state-transition event bus + `~/.overlord/ext-secrets.json` isolation.
4. Migrate **Agent Adapter** (`claude`, `codex`, `agy`, `pi`) + file-drop & low-frequency CLI runner + `/api/capabilities`.
5. Code-split **Workspace & Previewer** (`SidePanel` + `/ext/` sandboxed iframe + `/ext/theme.css`) and **Virtual Keyboard** (`InputDock`).
