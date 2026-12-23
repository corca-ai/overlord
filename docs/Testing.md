Verification combines fast Rust and TypeScript unit tests, an inert Design Atlas component gallery for visual checks, local git hooks, and a parallel GitHub Actions pipeline.

## Rust tests

- Run `cargo test --workspace` for all Rust unit tests (covering agent log parsing, viewport geometry, push crypto, daemon routes, quotas, file guards, and `overlord-core` extension contracts).
- Tests of the per-OS readers live in the module they test ([`src/procs/linux.rs`](../src/procs/linux.rs), [`src/metrics/macos.rs`](../src/metrics/macos.rs), and their siblings), so they compile only on that OS and inspect the test process itself.
- Unit tests do not require a live `tmux` server or network access; `unwrap` and `expect` are permitted inside test modules via [`clippy.toml`](../clippy.toml).

## Frontend tests

- Run `npm test` (`tsx --test tests/*.test.ts`) or `npm run test:coverage` for all frontend unit tests covering terminal input/swipe gestures, virtual keyboard/Hangul composition, pane trees, protocol parsing, extension capabilities, and file drawer logic.
- Tests target pure modules and lightweight DOM harnesses rather than full browser E2E, keeping runs under ~10 seconds.

## Visual verification (Design Atlas)

- Open `/design` on a running daemon or `http://127.0.0.1:5173/design.html` under `npm run dev` to inspect production Svelte components rendered with privacy-safe fixtures from [`web/src/design-fixtures.ts`](../web/src/design-fixtures.ts).
- Pass `?only=<panel>` (e.g. `dashboard-mobile`, `keyboard-arc`, `markdown-preview`, `settings-modal`) to isolate a panel, `theme=light` for the light theme, and `&capture=1` for clean screenshot framing.
- Run `npm run check:design` after changing the Atlas or a component it shows. [`scripts/check-design.ts`](../scripts/check-design.ts) opens the page in headless Chrome (`CHROME_PATH` overrides the browser) at 1600, 1440, 900, and 390px in both themes and fails on uncaught errors or any rule in [`web/src/design-checks.ts`](../web/src/design-checks.ts): missing specimens, a `--ground` that drifts from the terminal canvas, colors too close in OKLab, undersized text, deeper headings that outsize shallower ones, figures off the module grid, and content that overflows. Each token group sets its own `minDistance` in [`web/src/design-fixtures.ts`](../web/src/design-fixtures.ts). It does not check accessibility, and hooks and CI do not run it.
- Lay out new panels on the module grid in [`web/src/design.css`](../web/src/design.css): one module is a 390px phone frame, and the page shows three, two, or one. Register the panel in [`web/src/design-manifest.ts`](../web/src/design-manifest.ts), keeping chapters to whole rows.

## Git hooks and CI

- Enable local hooks once per clone with `git config core.hooksPath .githooks`.
- [`.githooks/pre-commit`](../.githooks/pre-commit) runs incremental lint, type-check, format, OKLCH, `cargo clippy`, `cargo deny`, `shellcheck`, and `gitleaks` checks on staged files (see [Coding standard.md](<Coding standard.md>)).
- [`.githooks/pre-push`](../.githooks/pre-push) runs `cargo test`, `npm test`, `knip`, and `cargo machete`.
- [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) runs three parallel jobs: `static-checks` (`ubuntu-latest`), `frontend` (`ubuntu-latest`), and `rust` (`macos-latest` and `ubuntu-latest`, using a placeholder `web/dist/index.html` so it starts without waiting for `frontend`; see [Architecture.md](Architecture.md)).
