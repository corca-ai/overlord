# Contributing to Overlord

Thanks for your interest in contributing to Overlord!

## Prerequisites

- **Rust** (stable toolchain) + `cargo-deny` (optional locally, enforced in CI) + `tokei` (for file-size checks)
- **Node.js 22+** and `npm`
- **tmux 3.2+** (for running the daemon against live sessions)
- **shellcheck** (for `scripts/*.sh` and `.githooks/*`)

## Local Development

```bash
# Install frontend dependencies
npm ci

# Start the Vite dev server (proxies API requests to 127.0.0.1:7378)
npm run dev

# In another terminal, run the Rust daemon
cargo run
```

### Design Atlas (Component Gallery)

Open **`/design`** on any running Overlord daemon — or **`http://127.0.0.1:5173/design.html`** while `npm run dev` is running — to inspect Overlord's production Svelte components rendered with inert, privacy-safe fixtures (Dashboard, Quota Bar, Spacebar Arc Menu, Markdown Preview, CodeMirror Editor, Settings Modal, Icons & Primitives).

- Filter to a single panel with `?only=<id>` (e.g. `?only=dashboard-mobile`, `?only=keyboard-arc`, `?only=markdown-preview`, `?only=settings-modal`).
- Add `&capture=1` for clean screenshot framing.

## Code Quality Gates

Enable the bundled pre-commit hook once per clone:

```bash
git config core.hooksPath .githooks
```

CI and the pre-commit hook enforce the following limits:

| Area | Check | Limit |
| :--- | :--- | :--- |
| TypeScript | `oxlint --type-aware --deny-warnings`, `tsrs --noEmit` | `<= 30` lines/fn, `<= 4` params, `<= 3` depth, complexity `<= 12`, `<= 500` lines/file |
| Svelte | `svelte-check --fail-on-warnings` | `<= 600` lines/file |
| CSS | `scripts/check-oklch.sh`, `scripts/check-shape.sh` | OKLCH colors only (no hex/`rgb`/`hsl`); corners and transitions from `shape.css` |
| Dead code | `npm run deadcode` (`knip`) | 0 unused files/exports |
| Bundle size | `npm run build` | Scripts loaded at start `<= 160 KB` gzipped |
| Rust | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny` | `<= 30` lines/fn, `<= 5` args, `<= 500` code lines/file (`tokei`), 0 `unwrap`/`expect`/`panic` |
| Shell | `shellcheck scripts/*.sh .githooks/*` | 0 warnings |

## Verification Before Opening a PR

```bash
npm run fmt:check
npm run check
npm run lint
npm run deadcode
npm test
npm run build
./scripts/check-oklch.sh
./scripts/check-shape.sh

cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
