Overlord is a mobile-first web dashboard for monitoring and controlling terminal coding agents (Claude Code, Codex, Antigravity `agy`, Pi) running inside `tmux` across one or more Macs or Linux hosts over Tailscale.

## Essentials

- **Platform & build dependency**: macOS and Linux Rust daemon (`libproc`/`sysctl` or `/proc`, `tmux` 3.2+) serving a Svelte 5 + TypeScript frontend. [`build.rs`](build.rs) embeds `web/dist/` into the Rust binary at compile time, so `npm run build` must run before `cargo build` or `cargo run` (in CI, `rust` uses a placeholder `web/dist/index.html`).
- **Core invariants**: Peer-to-peer multi-host (no central hub); read-only native agent detection (no agent hooks); demand-only live streaming via `tmux -C` (zero background polling when idle); loopback-only binding exposed exclusively via `tailscale serve`.
- **Non-obvious constraints**: OKLCH-only CSS colors (no Tailwind, no hex/`rgb`/`hsl`); zero `unwrap`/`expect`/`panic` in Rust production code; strict function/file length and cognitive complexity limits enforced by `.githooks/pre-commit` and CI.
- **Verification**:
  - Frontend: `npm run check && npm run lint && npm run fmt:check && npm run deadcode && npm test && npm run build`
  - Rust: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  - Docs: `awiki lint -root docs/`

## Documents

- System architecture, module map, and design decisions: [docs/Architecture.md](docs/Architecture.md)
- Core/extension boundary and runtime extension protocol: [docs/Extension architecture.md](<docs/Extension architecture.md>)
- Language, styling, and quality-gate standards: [docs/Coding standard.md](<docs/Coding standard.md>)
- Test suites, Design Atlas visual checks, and hooks/CI: [docs/Testing.md](docs/Testing.md)
- Documentation rules and structure: [docs/Documentation guide.md](<docs/Documentation guide.md>)
- Security threat model and trust boundaries: [SECURITY.md](SECURITY.md)
- Contributor setup and PR checklist: [CONTRIBUTING.md](CONTRIBUTING.md)
