Overlord consists of a single Rust daemon binary for macOS or Linux that embeds a Vite-built Svelte 5 frontend and communicates directly with peer hosts from the browser.

## Core design decisions

- **Peer-to-peer, no central hub**: Every host runs the same daemon on `127.0.0.1:7378`, exposed over Tailscale HTTPS (`7377`). Opening the UI on any host polls all configured peers directly from the browser.
- **Read-only native agent detection**: Instead of installing agent hooks, [`src/procs.rs`](../src/procs.rs) walks `tmux` pane process trees using macOS `libproc`/`sysctl` or Linux `/proc` (no `ps` subprocesses) and reads each agent's native session files.
- **Demand-only live terminals**: [`src/live/mod.rs`](../src/live/mod.rs) attaches `tmux -C` control mode only while a browser SSE stream is open, with zero background polling when idle.
- **Copies land where you are**: Text a program copies on the host reaches the clipboard of the device showing the pane. [`src/live/copied.rs`](../src/live/copied.rs) reads OSC 52 from the pane's own output, which works whatever `set-clipboard` says, and the automatic paste buffers `tmux load-buffer` fills; named buffers are some program's storage and are left alone. Only a copy within seconds of input from that page is taken, so a program cannot replace the clipboard on its own. [`web/src/terminal-copy.ts`](../web/src/terminal-copy.ts) starts the clipboard write inside the button's release and supplies the text when it arrives, because Safari refuses a write begun later; a refused copy becomes a button to press.
- **Compressed on the wire**: [`src/gzip.rs`](../src/gzip.rs) gzips API responses, and each live terminal as one continuous stream flushed per frame, so a frame costs about what changed since the last. `build.rs` packs code and styles ahead of time; the large icon font loads only when an icon is on screen.
- **Single self-contained binary**: [`build.rs`](../build.rs) reads `web/dist/` and generates `WEB_ASSETS` included by [`src/daemon/assets.rs`](../src/daemon/assets.rs), so deployed hosts need neither Node.js nor Rust.
- **One module per OS behind a shared interface**: Only [`src/procs.rs`](../src/procs.rs) and [`src/metrics.rs`](../src/metrics.rs) differ by platform; each selects its `macos.rs` or `linux.rs` primitives ([`src/procs/`](../src/procs/linux.rs), [`src/metrics/`](../src/metrics/linux.rs)) as a private `sys` module, so no caller carries a `cfg`. Linux reports GPU load only where sysfs publishes `gpu_busy_percent`, because other drivers need a vendor library or a subprocess.
- **Tailnet-only trust boundary**: The daemon has no built-in login and relies on Tailscale ACLs plus origin/host checks; see [SECURITY.md](../SECURITY.md) for the full threat model and mitigations.

## Backend modules

- [`src/daemon/`](../src/daemon/mod.rs): 16-worker `tiny_http` API server, origin/CORS guards, static/embedded asset serving, pane scan caching, and persisted `seen.json` state.
- [`src/procs.rs`](../src/procs.rs) and [`src/tmux.rs`](../src/tmux.rs): Process-tree inspection, agent classification, and `tmux` pane listing, capture, and input dispatch.
- [`src/file_state/`](../src/file_state/mod.rs), [`src/agy/`](../src/agy/mod.rs), and [`src/questions.rs`](../src/questions.rs): Bounded, checkpointed readers for Claude Code, Codex, Pi, and Antigravity (`agy`) transcripts, SQLite summaries, and pending approval/question prompts.
- [`src/live/`](../src/live/mod.rs) and [`src/viewport/`](../src/viewport/mod.rs): `tmux -C` SSE streaming, viewer-owned PTY sizing, layout restoration, and pane move/swap operations.
- [`src/files.rs`](../src/files.rs) and [`src/project.rs`](../src/project.rs): Canonical-path-validated file reading/editing, sandboxed `/view/` HTML previews, and Git working-tree diff listing.
- [`crates/overlord-core/`](../crates/overlord-core/src/lib.rs) and [`src/ext/`](../src/ext/mod.rs): Minimal core traits/contracts, external extension discovery/config/secrets, stateless CLI and file-drop runners, and CSP-sandboxed `/ext/` serving (see [Extension architecture.md](<Extension architecture.md>)).
- [`src/push.rs`](../src/push.rs), [`src/push_crypto.rs`](../src/push_crypto.rs), [`src/quota.rs`](../src/quota.rs), and [`src/settings.rs`](../src/settings.rs): RFC 8291 Web Push (VAPID), provider quota collection, and last-write-wins synced typography settings.

## Frontend modules

- [`web/src/App.svelte`](../web/src/App.svelte) and [`web/src/Detail.svelte`](../web/src/Detail.svelte): Responsive multi-host dashboard, 3-stage desktop sidebar, mobile icon rail with cube transitions, and History API routing.
- [`web/src/terminal.ts`](../web/src/terminal.ts) and [`web/src/VirtualKeyboard.svelte`](../web/src/VirtualKeyboard.svelte): `ghostty-web` terminal rendering, touch/swipe gesture handling, Hangul 2-bulsik composer, and spacebar arc menu. [`web/src/selection.ts`](../web/src/selection.ts) selects text on the page by a mouse drag where the pane has no mouse reporting, or with Shift held where it has.
- [`web/src/FileDrawer.svelte`](../web/src/FileDrawer.svelte) and [`web/src/Preview.svelte`](../web/src/Preview.svelte): Project file browser, Git diff view, CodeMirror 6 editor, Markdown/MathJax/Mermaid preview, and sandboxed HTML element picker. Beside the terminal, a full screen button grows the panel over the whole window without resizing the terminal; Escape returns it before it closes.
- [`web/vendor/`](../web/vendor/): Vendored runtime assets (`ghostty-web`, fonts, icons) updated via `scripts/vendor-*.sh`.

## Build and deployment

Vite builds [`web/src/`](../web/src/) into `web/dist/` (checked against the bundle budget in [Coding standard.md](<Coding standard.md>)), and `cargo build --release` embeds it into the binary. [`scripts/install.sh`](../scripts/install.sh) installs `~/.local/bin/overlord`, registers the `dev.overlord.daemon` LaunchAgent (macOS) or `systemd` user unit (Linux), and configures `tailscale serve`; the daemon goes by the host's Tailscale name when the computer's own name is not in the host list. [`scripts/deploy.sh`](../scripts/deploy.sh) deploys to all hosts in `~/.config/overlord/hosts.env`, which stays on each machine and out of the repository. It asks each host for its chip first, so Apple silicon and Intel Macs each get their own binary, and it skips a host it cannot build for. See [Testing.md](Testing.md) for verification workflows.
