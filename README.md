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

## External notifications

A local process can send to selected existing Web Push subscriptions with
`POST /api/push/send`, `X-Overlord: 1`, and JSON fields `title`, `body`, `url`,
`tag`, and `endpoints` (an array of subscription endpoints). An empty list sends
to nobody. The response partitions unique requested endpoints into `sent` (push
service accepted), `rejected` (service returned 4xx), `unknown` (transport or
other service response) and `not_attempted` (disabled, unregistered, or unable
to initialize the sender). Acceptance does not establish delivery to a device.
The Web Push extension must be enabled.
The sender chooses the target subscriptions and owns event filtering.

Set `OVERLORD_PUSH_EXTERNAL_PATH_PREFIX` to an absolute path ending in `/` to
permit links within that path on the Overlord origin. Cross-origin HTTPS links
also require `OVERLORD_PUSH_EXTERNAL_ORIGIN` to be the exact bare origin without
a trailing slash. Without a valid path prefix the send endpoint rejects all
links. `GET /api/push/external-origin` returns the valid configured origin or
null for an enrollment handshake. External pushes are shown even if an Overlord
window is visible.

`POST /api/push/contains` with `X-Overlord: 1` and JSON `{"endpoint":"..."}`
returns `{"subscribed":true}` or false for membership at request time. Both
POST endpoints accept direct local connections without Origin or forwarding
headers; the normal peer check and its platform limits in SECURITY.md apply.
A subscription can disappear after membership is checked.
`POST /api/push/readiness` takes `{"endpoint":"...","url":"..."}` with the
same local restrictions and returns `subscribed`, `enabled`,
`destination_allowed`, and `ready` booleans. `ready` is true only when all
three checks pass at that moment.
