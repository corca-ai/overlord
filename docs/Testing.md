Verification combines fast Rust and TypeScript unit tests that run the real daemon routes and the real page without a server or a browser, an inert Design Atlas component gallery for visual checks, local git hooks, and a parallel GitHub Actions pipeline.

## Rust tests

- Run `cargo test --workspace` for all Rust unit tests (covering agent log parsing, viewport geometry, push crypto, daemon routes, quotas, file guards, and `overlord-core` extension contracts).
- Tests of the per-OS readers live in the module they test ([`src/procs/linux.rs`](../src/procs/linux.rs), [`src/metrics/macos.rs`](../src/metrics/macos.rs), and their siblings), so they compile only on that OS and inspect the test process itself.
- Tests talk to a model of `tmux` ([`src/tmux/fake.rs`](../src/tmux/fake.rs)), and no test can reach the server you work in: without a model or a server of its own, a test's `tmux` command fails. Some tests start a real `tmux` on a private socket. One runs the same window and pane changes on the model and on the real server and compares them ([`src/viewport/tests/contract.rs`](../src/viewport/tests/contract.rs)), which is what lets the others trust the model; extend its story when Overlord uses `tmux` in a new way. Others follow live streams, the lasting client, and grouped sessions. All are skipped where `tmux` is missing, unless `OVERLORD_REQUIRE_TMUX` is set, as in CI.
- Requests go straight into the router ([`src/daemon/tests/http.rs`](../src/daemon/tests/http.rs)), so guards, routes, and answers are tested without a port; only tests of connections and uploads open one on loopback. State files go to a folder per test ([`src/test_dir.rs`](../src/test_dir.rs)).
- Transcripts are read in portions that tests shrink to a sixteenth (`UNIT` in [`src/file_state/mod.rs`](../src/file_state/mod.rs)). Write a large transcript in terms of `UNIT`, `TAIL`, or `MAX_RECORD`, never in bytes, so it stays small and still crosses the same limits.
- `unwrap` and `expect` are permitted inside test modules via [`clippy.toml`](../clippy.toml).

## Frontend tests

- Run `npm test` or `npm run test:coverage` for all frontend unit tests covering terminal input/swipe gestures, virtual keyboard/Hangul composition, pane trees, protocol parsing, extension capabilities, and file drawer logic.
- Decisions live in plain modules and classes, not in components, so most tests need no document. A class in a `.svelte.ts` file holds the state of a view, and what it needs from the page comes in through its constructor. Its test imports [`tests/page/plain.ts`](../tests/page/plain.ts), which has history, storage, and media queries but no elements, and [`tests/page/host.ts`](../tests/page/host.ts), which plays the daemons.
- `tests/app-*.test.ts` mount the whole `App.svelte` in Node with a virtual DOM and the real terminal engine: [`tests/page/svelte-loader.ts`](../tests/page/svelte-loader.ts) compiles the components, and [`tests/page/page.ts`](../tests/page/page.ts) is the user, who opens, types, swipes, and reads what the canvas was asked to draw. They are slow, so they only show that the parts are connected: one test for each connection, and none for a case that a class can be asked about.
- The compiled components are kept in `node_modules/.cache/overlord-page/` and compiled anew when their source, Svelte, or the loader changes.
- Test code that waits, such as a long press, on the clock of [`tests/page/clock.ts`](../tests/page/clock.ts): after `useClock()`, time passes only with `pass(ms)`, so nothing is really waited for. `useClock(true)` stops the time of day too.
- Write a unit test without a document first. If that is not possible because the decision is made in a component, move the decision out. A virtual DOM has no layout and no GPU, so only questions of layout belong in a browser, and `npm run check:design` is the one check that opens one.

## Accuracy of states

- Run `npx tsx scripts/state-accuracy.ts <minutes> <daemon url>...` after changing how a state is found, before and after on the same hosts. [`scripts/state-accuracy.ts`](../scripts/state-accuracy.ts) follows the session stream as a dashboard does, reads each agent's screen every second, and reports how often and for how long the two disagree. It only reads, and takes the state from what the agent's own footer or prompt says, so a new release of an agent may need new signs.

## Visual verification (Design Atlas)

- Open `/design` on a running daemon or `http://127.0.0.1:5173/design.html` under `npm run dev` to inspect production Svelte components rendered with privacy-safe fixtures from [`web/src/design-fixtures.ts`](../web/src/design-fixtures.ts).
- Pass `?only=<panel>` (e.g. `dashboard-mobile`, `keyboard-arc`, `markdown-preview`, `settings-modal`) to isolate a panel, `theme=light` for the light theme, and `&capture=1` for clean screenshot framing.
- Run `npm run check:design` after changing the Atlas or a component it shows. [`scripts/check-design.ts`](../scripts/check-design.ts) opens the page in headless Chrome (`CHROME_PATH` overrides the browser) at 1600, 1440, 900, and 390px in both themes and fails on uncaught errors or any rule in [`web/src/design-checks.ts`](../web/src/design-checks.ts): missing specimens, a `--ground` that drifts from the terminal canvas, colors too close in OKLab, undersized text, deeper headings that outsize shallower ones, figures off the module grid, and content that overflows. Each token group sets its own `minDistance` in [`web/src/design-fixtures.ts`](../web/src/design-fixtures.ts). It does not check accessibility. CI runs it; hooks do not.
- Lay out new panels on the module grid in [`web/src/design.css`](../web/src/design.css): one module is a 390px phone frame, and the page shows three, two, or one. Register the panel in [`web/src/design-manifest.ts`](../web/src/design-manifest.ts), keeping chapters to whole rows.

## Git hooks and CI

- Enable local hooks once per clone with `git config core.hooksPath .githooks`.
- [`.githooks/pre-commit`](../.githooks/pre-commit) runs incremental lint, type-check, format, OKLCH, `cargo clippy`, `cargo deny`, `shellcheck`, and `gitleaks` checks on staged files (see [Coding standard.md](<Coding standard.md>)).
- [`.githooks/pre-push`](../.githooks/pre-push) runs `cargo test --workspace`, `npm test`, `knip`, and `cargo machete`.
- [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) runs three parallel jobs: `static-checks` (`ubuntu-latest`), `frontend` (`ubuntu-latest`), and `rust` (`macos-latest` and `ubuntu-latest`, using a placeholder `web/dist/index.html` so it starts without waiting for `frontend`; see [Architecture.md](Architecture.md)). It fails when line coverage drops below the floor given to `cargo llvm-cov` there or to `test:coverage` in [`package.json`](../package.json); raise a floor when coverage has grown well past it.
