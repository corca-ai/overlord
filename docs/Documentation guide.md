This document defines how to write and maintain project docs. ALWAYS CONSULT A HUMAN COLLEAGUE BEFORE YOU MODIFY THIS DOCUMENT.

## Goal

Keep docs easy to scan and trust for both humans and agents.

## Rules

- Treat docs like code: remove duplication, keep intent explicit and concise, and delete unreachable docs.
- Write one shared doc for both humans and agents; only split audience-specific docs when truly necessary.
- Prefer small, focused docs over long mixed docs.
- Use Wikipedia naming conventions, e.g. `docs/Coding standard.md`.
- Keep markdown docs flat under `docs/` without subdirectories (`docs/screenshots/` holds binary README images only).
- Keep [AGENTS.md](../AGENTS.md) minimal with always-needed essentials and link out to detailed docs under `docs/` (dynamic context discovery).
- Document non-obvious decisions and constraints; omit obvious advice.
- Describe what each linked document contains so readers can decide when to open it.
- Keep explanations brief and link directly to the relevant source files or configs, e.g. [`build.rs`](../build.rs).
- Run `awiki lint -root docs/` after editing docs and fix all reported issues.

## Structure

- A document's filename serves as its title; do not repeat it as a top-level `#` heading.
- Start with a single summary paragraph covering the whole document, followed by `## Section` headings.
- Place links naturally inside sentences so readers understand the context.
