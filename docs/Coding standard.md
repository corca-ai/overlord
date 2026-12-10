Overlord enforces strict static limits across Rust, TypeScript, Svelte, CSS, and shell scripts so every module stays small, predictable, and safe against malformed input.

## Rust

- Edition 2024, formatted with `cargo fmt` ([`rustfmt.toml`](../rustfmt.toml)) and linted with `cargo clippy --all-targets -- -D warnings`.
- Production code denies `unwrap_used`, `expect_used`, `panic`, `dbg_macro`, `todo`, and `unimplemented` ([`Cargo.toml`](../Cargo.toml)); `unwrap`/`expect` are allowed in tests ([`clippy.toml`](../clippy.toml)).
- Size and complexity limits: `<= 30` lines per function, `<= 5` arguments, cognitive complexity `<= 12` ([`clippy.toml`](../clippy.toml)), and `<= 500` code lines per file in `src/`.
- Dependency hygiene: `cargo machete` (no unused dependencies) and `cargo deny check advisories bans licenses sources` ([`deny.toml`](../deny.toml)).

## TypeScript and Svelte

- Type-checked with `svelte-check --fail-on-warnings` and `tsrs --noEmit`, linted with `oxlint --type-aware --deny-warnings` ([`.oxlintrc.json`](../.oxlintrc.json)), and formatted with `oxfmt` ([`.oxfmtrc.json`](../.oxfmtrc.json)).
- Limits in `web/src/`: `<= 30` lines per function, `<= 4` parameters, `<= 3` nesting depth, cognitive complexity `<= 12` ([`scripts/check-cognitive-complexity.ts`](../scripts/check-cognitive-complexity.ts)), `<= 500` lines per `.ts` file, `<= 600` lines per `.svelte` file, no explicit `any`, and no circular imports (`import/no-cycle`).
- Dead code and bundle budget: `knip` ([`knip.json`](../knip.json)) enforces zero unused files, exports, or dependencies; `npm run build` fails if the gzipped main `index-*.js` bundle exceeds `100 KB`.

## CSS and styling

- No Tailwind or external CSS frameworks; styles live in plain CSS (`web/src/app.css`, `web/src/vkb.css`, and the light/dark colour tokens in `web/src/theme.css`) and scoped Svelte blocks.
- Colors must use `oklch(...)` exclusively — no hex, `rgb()`, or `hsl()` literals — enforced by [`scripts/check-oklch.sh`](../scripts/check-oklch.sh). Components use the tokens of `web/src/theme.css` (`var(--surface)`, `var(--ink-84-8)`, ...), never an oklch literal, so both colour modes stay legible; text pairs must reach 4.5:1 in light and dark.
- Continuous animations must stay GPU-composited and pause when off-screen via the shared `IntersectionObserver` in [`web/src/flip-observers.ts`](../web/src/flip-observers.ts).

## Shell, docs, and security

- All scripts in `scripts/*.sh` and `.githooks/*` must pass `shellcheck` with zero warnings.
- Markdown documentation follows [Documentation guide.md](<Documentation guide.md>) and is linted with `awiki lint -root docs/`.
- Staged changes and commit history are scanned with `gitleaks` ([`.gitleaks.toml`](../.gitleaks.toml)). See [Testing.md](Testing.md) for how hooks and CI run these gates, and [Architecture.md](Architecture.md) for system structure.
