Overlord enforces strict static limits across Rust, TypeScript, Svelte, CSS, and shell scripts so every module stays small, predictable, and safe against malformed input.

## Rust

- Edition 2024, formatted with `cargo fmt` ([`rustfmt.toml`](../rustfmt.toml)) and linted with `cargo clippy --workspace --all-targets -- -D warnings`.
- Production code denies `unwrap_used`, `expect_used`, `panic`, `dbg_macro`, `todo`, and `unimplemented` ([`Cargo.toml`](../Cargo.toml)); `unwrap`/`expect` are allowed in tests ([`clippy.toml`](../clippy.toml)).
- Size and complexity limits: `<= 30` lines per function, `<= 5` arguments, cognitive complexity `<= 12` ([`clippy.toml`](../clippy.toml)), and `<= 500` code lines per file in `src/` and `crates/`, tests included.
- Dependency hygiene: `cargo machete` (no unused dependencies) and `cargo deny check advisories bans licenses sources` ([`deny.toml`](../deny.toml)), for macOS and Linux alike.

## TypeScript and Svelte

- Type-checked with `svelte-check --fail-on-warnings` and `tsrs --noEmit`, linted with `oxlint --type-aware --deny-warnings` ([`.oxlintrc.json`](../.oxlintrc.json)), and formatted with `oxfmt` ([`.oxfmtrc.json`](../.oxfmtrc.json)).
- Limits in `web/src/`: `<= 30` lines per function, `<= 4` parameters, `<= 3` nesting depth, cognitive complexity `<= 12` ([`scripts/check-cognitive-complexity.ts`](../scripts/check-cognitive-complexity.ts)), `<= 500` lines per `.ts` file, `<= 600` lines per `.svelte` file, no explicit `any`, and no circular imports (`import/no-cycle`).
- Dead code and bundle budget: `knip` ([`knip.json`](../knip.json)) enforces zero unused files, exports, or dependencies; `npm run build` fails if the scripts that `index.html` loads at start exceed `160 KB` gzipped ([`scripts/check-bundle.sh`](../scripts/check-bundle.sh)).

## CSS and styling

- No Tailwind or external CSS frameworks; styles live in plain CSS (`web/src/app.css`, `web/src/vkb.css`) and scoped Svelte blocks.
- [`web/src/color.css`](../web/src/color.css) owns every color. It states a few seeds and computes the rest from them: surfaces step away from `--ground`, inks fade from `--fg`, signals share the strength of `--work` at another hue, and agent and syntax categories rotate one color by equal angles. Choose a token by what it means, never because its color happens to match: a red thing that is not an error gets its own name. Elsewhere use a token, or derive a one-off with `oklch(from var(--token) ...)`; [`scripts/check-oklch.sh`](../scripts/check-oklch.sh) rejects numeric `oklch()` and lightness math outside that file.
- A theme is the six numbers at the top of `color.css` (`--day`, `--pole`, `--rise`, `--reach`, `--tint`, `--shade`) selected by `data-theme`, never a second palette. Ink, signals, and pressed states are distances from a pole behind the reading ground, and that axis flips. Raised surfaces always step toward the light, and that axis does not. Emphasis on a color is brightness in dark mode and chroma in light mode, switched by `--night` and `--day`, because moving farther from the light ground only turns a color black. Give a borderless control `box-shadow: var(--raised)`, because a white control on a white panel has no other edge. Any element may set `data-theme` to keep its own: the terminal stage, with its switch banner, is `terminal`, which stays dark unless Settings lets it be light on that device, and the file panel inside it returns to the app's theme with `app`. A light terminal uses the palette in [`web/src/terminal-palette.ts`](../web/src/terminal-palette.ts) and moves text that is too faint in OKLCH lightness only, because agents pick many colors for a dark ground; a dark terminal paints exactly what the program asked for. No other file may reuse a token's name for something else. The app follows the system unless Settings picks a theme for that device ([`web/src/theme.ts`](../web/src/theme.ts)). Use `--on-solid` for text on solid fills, `--veil` for hover tints and borders, and `--shadow` for depth.
- Colors must use `oklch(...)` exclusively — no hex, `rgb()`, or `hsl()` literals — enforced by [`scripts/check-oklch.sh`](../scripts/check-oklch.sh).
- [`web/src/shape.css`](../web/src/shape.css) owns corners (`--r-mark`, `--r-control`, `--r-panel`, `--r-pill`) and transition times (`--press`, `--state`, `--move`), enforced by [`scripts/check-shape.sh`](../scripts/check-shape.sh).
- Continuous animations must stay GPU-composited and pause when off-screen via the shared `IntersectionObserver` in [`web/src/flip-observers.ts`](../web/src/flip-observers.ts).

## Shell, docs, and security

- All scripts in `scripts/*.sh` and `.githooks/*` must pass `shellcheck` with zero warnings.
- Markdown documentation follows [Documentation guide.md](<Documentation guide.md>) and is linted with `awiki lint -root docs/`.
- Staged changes and commit history are scanned with `gitleaks` ([`.gitleaks.toml`](../.gitleaks.toml)). See [Testing.md](Testing.md) for how hooks and CI run these gates, and [Architecture.md](Architecture.md) for system structure.
