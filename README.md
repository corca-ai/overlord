# Overlord

A fast, mobile-first web dashboard for monitoring and controlling terminal coding agents (**Claude Code**, **Codex**, **Antigravity `agy`**, and **Pi**) running inside `tmux` across one or more Macs over Tailscale (or locally on a single Mac).

No central hub, no agent hooks required, and zero background polling when nobody is watching.

![Desktop Workspace](docs/screenshots/desktop-workspace.png)

| Mobile Dashboard & Quotas | Spacebar Arc Menu | Markdown & Math Preview | Synced Settings |
| :---: | :---: | :---: | :---: |
| ![Dashboard](docs/screenshots/dashboard.png) | ![Arc Menu](docs/screenshots/keyboard-arc.png) | ![Markdown Preview](docs/screenshots/markdown-preview.png) | ![Settings](docs/screenshots/settings.png) |

## Features

- **Multi-host, peer-to-peer dashboard**: Every Mac runs the same lightweight Rust daemon. Open the dashboard on any host and it polls all configured peers directly from the browser.
- **Native read-only agent detection**: Inspects `tmux` pane process trees via macOS `libproc`/`sysctl` (no `ps`) and reads each agent's own files without installing agent hooks:
  - **Claude Code**: reads PID-specific `~/.claude/sessions/<pid>.json` and transcript turns. *(Optional: `scripts/install.sh` installs a lightweight Claude statusline wrapper to capture live rate-limit quotas; pass `--no-statusline` to skip modifying `~/.claude/settings.json`.)*
  - **Codex**: matches open rollout JSONL files (and verifies `[tui].terminal_title` thread IDs to disambiguate multiple panes in the same directory).
  - **Antigravity (`agy`)**: reads opened conversation logs and `conversation_summaries.db` in read-only/immutable SQLite mode, including tool-confirmation prompts.
  - **Pi**: matches transcript FDs, managed `.bin/pi` binaries, or verified bridge session IDs.
- **Adaptive desktop & mobile workspace**:
  - **Desktop 3-stage resizable sidebar**: Drag the divider smoothly between **full** (quotas + sparklines + request/response previews), **compact** (icon + dir/branch), and a fixed **`40px` icon rail** with zero vertical jump.
  - **Desktop side-by-side panel**: Clicking a file link or opening the file browser opens a resizable right-hand panel alongside the live terminal so you can read, edit, or inspect HTML while typing in the terminal.
  - **Mobile persistent icon rail**: Keep a `40px` icon rail beside the terminal (toggleable in Settings), switch panes with 3D cube transitions, and **press & hold any rail icon for 0.5s** to unfold its `dir`, `branch`, and latest message to the right (slide away to cancel, release to open).
- **OKLCH live status, Web Push & dynamic favicon**:
  - **Unread & attention highlights**: Finished agents show a blue left-edge triangle and row tint; agents waiting on your approval or question show an amber highlight. Opening the terminal on any device marks it seen on the host daemon (`~/.overlord/seen.json`), clearing the highlight across all devices.
  - **Dynamic SVG favicon & Web Push**: The browser tab favicon displays a live notification dot whenever any session is unread or needs input, paired with native Web Push (VAPID + RFC 8291 `aes128gcm`) including iOS Home Screen PWA notifications.
  - **Battery-friendly CSS animations**: Spinning green activity rings and airport-board `FlipLine` tickers run via GPU-composited CSS animations with shared `IntersectionObserver` pausing when off-screen.
- **Event-driven live terminal**: Uses Ghostty (`ghostty-web`) over HTTP/2 SSE backed by `tmux` control mode (`-C`) with adaptive 1:1 terminal columns. Viewports stay sized across pane switches, restore cleanly when closed, and yield automatically to desktop `tmux` clients on keypress.
- **Custom mobile virtual keyboard**:
  - Full-width QWERTY + Korean 2-bulsik (`EN`/`한`) toggle with built-in Hangul composer.
  - Vertical swipe-up stacks for brackets, symbols, `Ctrl`/`Tab` (on `esc`), and `copy`/`paste` (on `⌫`), plus multi-touch `Shift`/`Ctrl` hold-chording.
  - Swipe left/right for 24 terminal/readline/tmux shortcuts (`Home`, `End`, `PgUp`, `PgDn`, `^A`–`^Z`, `⇧⇥`, `Del`).
  - **Spacebar swipe-up arc menu**: Swipe up from the spacebar with either thumb to smoothly curve through **Settings**, **Files**, and **Reload** with radially aligned icons and labels.
- **Built-in CodeMirror 6 editor, Git diff, file viewer & HTML Element Picker**:
  - Browse project files and Git working-tree diffs from the bottom-aligned file drawer.
  - Edit source files in-place with CodeMirror 6, preview rendered Markdown with GFM tables, **MathJax** math, and **Mermaid** diagrams, inspect zoomable images and PDFs, or view local HTML in a CSP-sandboxed `/view/` iframe.
  - **HTML Element Picker (`⌘⇧I`)**: Click the inspect icon in the HTML viewer footer (or press `Cmd+Shift+I` even while focused in the terminal) and click any element to copy an agent-ready reference (`` `rel/path.html` (`selector`) "text" ``) to your clipboard and snap focus straight back to the terminal.
  - Tap or click file paths (with `:line` jumps) and OSC 8 / URL links directly in terminal output.
- **Cross-host synced settings**: Separate **Mobile** and **Desktop** typography profiles (UI scale, terminal font size/line-height, editor font size/line-height) plus mobile rail toggle; changes sync automatically across all configured hosts using last-write-wins timestamps.
- **Deep links & History API routing**: Every open terminal, file preview, and drawer state has a shareable URL (`/t/<host>/<pane>`) with native browser Back/Forward support.
- **Per-host metrics & provider quotas**: Live CPU/GPU/MEM sparklines and quota headroom pie charts aligned to the session tree.

## Requirements

- **macOS** (uses `libproc`, `sysctl`, and `launchd` LaunchAgents)
- **tmux** (3.2+)
- **Tailscale** with `tailscale serve` enabled on your tailnet *(optional if you only want to run locally on `127.0.0.1`)*
- **Build-time only**: Rust toolchain (`cargo`) and Node.js 22+ (`npm`) — prebuilt binaries embed the entire frontend and need neither Rust nor Node on target hosts.

## Quick Start

### 1. Local-only preview (no Tailscale required)

If you want to try Overlord on a single Mac without setting up Tailscale or a LaunchAgent:

```sh
git clone https://github.com/akngs/overlord.git
cd overlord
npm ci --ignore-scripts
npm run build
cargo run --release -- daemon --listen 127.0.0.1:7378
```

Open `http://127.0.0.1:7378` in your browser (and `/design` to browse the interactive Design Atlas).

### 2. Single Mac (Tailscale HTTPS + LaunchAgent)

**Option A — Prebuilt release (no Rust or Node required):**
Download the tarball for your Mac (`aarch64-apple-darwin` or `x86_64-apple-darwin`) from [GitHub Releases](https://github.com/akngs/overlord/releases), extract it, and run:

```sh
./scripts/install.sh
```

**Option B — Build from source:**

```sh
git clone https://github.com/akngs/overlord.git
cd overlord
scripts/install.sh
```

This builds the Svelte/TypeScript frontend and Rust release binary, installs `~/.local/bin/overlord`, loads the `dev.overlord.daemon` LaunchAgent on `127.0.0.1:7378` (with `AbandonProcessGroup=true` so `tmux` sessions created from Overlord survive daemon upgrades), and exposes it tailnet-only via `tailscale serve --https=7377`.

Pass `--no-statusline` if you prefer not to configure Claude Code's quota statusline in `~/.claude/settings.json`.

Open `https://<your-host>.<your-tailnet>.ts.net:7377` from any device on your tailnet.

> **Tip (iPhone / iPad):** In Safari, tap **Share → Add to Home Screen** to run Overlord as a full-screen standalone web app and enable iOS Web Push notifications.

### 3. Multiple Macs

Create `~/.config/overlord/hosts.env` (outside the repository) listing your Tailscale hostnames:

```sh
OVERLORD_HOSTS="mac-studio macbook-pro mac-mini"
```

Run `scripts/install.sh` once on each Mac (or pass `OVERLORD_HOSTS="..." scripts/install.sh`). After initial setup, you can build once and deploy in parallel to all hosts over SSH:

```sh
scripts/deploy.sh
```

### 4. Recommended Codex Title Config

To disambiguate multiple Codex panes in the same directory, add to `~/.codex/config.toml` on each host:

```toml
[tui]
terminal_title = ["run-state", "thread-name", "thread-id"]
```

### Upgrade & Uninstall

Re-run `scripts/install.sh` (single Mac) or `scripts/deploy.sh` (multi-Mac) to upgrade in place. To remove the LaunchAgent, `tailscale serve` mapping, statusline wrapper, and binary:

```sh
scripts/install.sh --uninstall
```

## Controls & Gestures

| Context | Action | Result |
| --- | --- | --- |
| **Pane list** | Swipe left (or right-click) a host/pane | Create new `tmux` window or pane (auto-starts detached `overlord` tmux session if none exists) |
| **Pane list** | Press & hold a pane, then drag | Swap, reorder, join another window, or break out to `+ New window` |
| **Desktop sidebar** | Drag divider (double-click to reset) | Resize smoothly across full / compact / `40px` icon rail |
| **Mobile icon rail** | Tap an icon | Switch pane with 3D cube transition |
| **Mobile icon rail** | Press & hold `0.5s` | Unfold `dir`, `branch`, and latest message to the right (slide away to cancel, release to open) |
| **Terminal** | Swipe left / right | Switch to next / previous pane with 3D cube transition |
| **Terminal** | Tap or click a file path / URL | Open preview/editor (side-by-side right panel on desktop, overlay on mobile) |
| **HTML preview** | `Cmd+Shift+I` or inspect icon | Pick any HTML element to copy `` `relpath` (`selector`) "text" `` for your coding agent |
| **Virtual keyboard** | Swipe up on any key | Shift / stacked symbols (`esc` → `Tab`/`Ctrl`, `⌫` → `copy`/`paste`) |
| **Virtual keyboard** | Swipe left / right on number row | Switch to terminal/tmux shortcut keys (`^A`–`^Z`, `PgUp`, `PgDn`, `⇧⇥`) |
| **Virtual keyboard** | Swipe up from `space` | Adaptive thumb arc menu (**Settings**, **Files**, **Reload**) |

## Troubleshooting

- **`tailscale serve` fails during install**: Enable **MagicDNS** and **HTTPS Certificates** in your Tailscale admin console, then re-run `scripts/install.sh`.
- **iOS push notifications don't arrive**: iOS Safari only exposes Web Push to apps launched from the Home Screen (**Share → Add to Home Screen**), and requires a valid HTTPS origin (provided automatically by `tailscale serve`).
- **Daemon not responding**: Check logs at `~/Library/Logs/overlord.log` and status via `launchctl list | grep overlord`.
- **No panes detected**: Run `~/.local/bin/overlord scan` to inspect what `tmux` panes and agent processes are detected locally.
- **Multiple Codex panes in one folder look mixed up**: Add the `[tui]` `terminal_title` setting shown above to `~/.codex/config.toml`.

## Configuration

| Environment variable | Default | Description |
| --- | --- | --- |
| `OVERLORD_HOSTS` | `$(hostname -s)` | Space-separated Tailscale hostnames for peer polling and deployment (also read from `~/.config/overlord/hosts.env`). |
| `OVERLORD_PORT` | `7377` | Public HTTPS port exposed via `tailscale serve`. |
| `OVERLORD_LOCAL_PORT` | `7378` | Local loopback port bound by the daemon (`127.0.0.1`). |
| `OVERLORD_LABEL` | `dev.overlord.daemon` | macOS LaunchAgent label. |
| `OVERLORD_VAPID_SUBJECT` | `mailto:overlord@example.com` | Optional VAPID `sub` contact claim (`mailto:...` or `https://...`) used for Web Push JWTs. |
| `CLAUDE_CONFIG_DIR` | `~/.claude` | Optional custom Claude Code config directory. |
| `CODEX_HOME` | `~/.codex` | Optional custom Codex home directory. |

## Architecture

- `src/daemon/` — HTTP API server (16 workers), `Host`/`Origin`/`Sec-Fetch-Site` guards, embedded assets, and persisted `seen.json` state.
- `src/procs.rs` — macOS `libproc`/`sysctl` process tree inspection and agent classification.
- `src/tmux.rs` — `tmux` pane listing, screen capture, paste, and key dispatch.
- `src/file_state/`, `src/agy/`, `src/questions.rs` — Bounded, checkpointed native agent state readers.
- `src/live.rs` — Demand-only HTTP/2 SSE streaming backed by `tmux -C` control mode.
- `src/viewport/` — Viewer-owned PTY sizing, layout restoration, and pane moves.
- `src/files.rs`, `src/git.rs` — Allowlisted, path-validated file preview/edit, sandboxed `/view/`, and Git diff endpoints.
- `src/push.rs`, `src/push_crypto.rs`, `src/settings.rs` — RFC 8291 Web Push delivery and synced typography settings storage.
- `web/src/` — Svelte 5 + strict TypeScript frontend, bundled by Vite and embedded into the Rust binary via `build.rs`.

## Development & Design Atlas

```sh
# Start Vite dev server (proxies API requests to 127.0.0.1:7378)
npm run dev

# Open the Design Atlas component gallery (also available at /design on any running host):
# http://127.0.0.1:5173/design.html

# Frontend unit tests, type-check, and production bundle
npm test
npm run build

# Rust unit tests and local pane scanner
cargo test
cargo run -- scan
```

## Contributing & Security

- See [AGENTS.md](AGENTS.md) for the engineering and AI-agent documentation index (architecture, coding standards, testing, and documentation guide).
- See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, code quality gates, and pull request guidelines.
- See [SECURITY.md](SECURITY.md) for the threat model, trust boundaries, and vulnerability reporting process.
- Licensed under the [MIT License](LICENSE).
