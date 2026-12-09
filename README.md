# Overlord

A mobile-first web dashboard for monitoring and controlling terminal coding agents (**Claude Code**, **Codex**, **Antigravity `agy`**, and **Pi**) running inside `tmux` across one or more macOS or Linux hosts over Tailscale.

Peer-to-peer across hosts with no central hub, read-only native agent detection with no hooks, and demand-only live streaming via `tmux -C` with zero idle polling.

![Desktop Workspace](docs/screenshots/desktop-workspace.png)

| Mobile Dashboard & Quotas | Spacebar Arc Menu | Markdown & Math Preview | Synced Settings |
| :---: | :---: | :---: | :---: |
| ![Dashboard](docs/screenshots/dashboard.png) | ![Arc Menu](docs/screenshots/keyboard-arc.png) | ![Markdown Preview](docs/screenshots/markdown-preview.png) | ![Settings](docs/screenshots/settings.png) |

## Quick Start

Requires **macOS** or **Linux**, **tmux 3.2+**, and **Tailscale** (`tailscale serve`), or run locally on `127.0.0.1` without Tailscale.

```sh
# Install LaunchAgent (macOS) or systemd user unit (Linux) + Tailscale HTTPS
git clone https://github.com/corca-ai/overlord.git && cd overlord
scripts/install.sh
```

For local-only preview without installing a user service:

```sh
npm ci --ignore-scripts && npm run build && cargo run --release -- daemon --listen 127.0.0.1:7378
```

## Documentation

- [AGENTS.md](AGENTS.md) — Project essentials, invariants, and verification commands.
- [docs/Architecture.md](docs/Architecture.md) — System architecture, module map, and design decisions.
- [docs/Extension architecture.md](<docs/Extension architecture.md>) — Core/extension boundary, runtime extension protocol, and starter examples.
- [docs/Coding standard.md](<docs/Coding standard.md>) — Language rules, OKLCH-only CSS, and quality-gate limits.
- [docs/Testing.md](docs/Testing.md) — Rust/frontend test suites, Design Atlas (`/design`), and pre-commit/CI gates.
- [SECURITY.md](SECURITY.md) — Threat model, loopback/origin guards, and vulnerability reporting.
- [CONTRIBUTING.md](CONTRIBUTING.md) — Development setup and pull request checklist.
- [LICENSE](LICENSE) — MIT License.
