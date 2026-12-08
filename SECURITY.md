# Security Policy

## Threat Model & Deployment Boundary

Overlord is designed to run **exclusively inside a private network** — specifically bound to `127.0.0.1` and exposed to your own devices via [`tailscale serve`](https://tailscale.com/kb/1312/serve).

- **No built-in user authentication**: Overlord relies on your tailnet (Tailscale identity and ACLs) to authenticate who can reach the daemon.
- **Do NOT expose Overlord to the public internet** (e.g. via `tailscale funnel`, port forwarding, or an unauthenticated reverse proxy). Anyone who can reach the daemon can inspect and send keystrokes to your `tmux` sessions and read/edit files accessible to the daemon user.

## Built-in Mitigations

Even within a tailnet, Overlord applies defense-in-depth protections:

1. **Loopback binding by default**: The server binds to `127.0.0.1:7378` (`OVERLORD_LOCAL_PORT` overrides the local port, exposed via `tailscale serve --https=7377`).
2. **Origin, Host & CORS guards**: Every API request enforces `Host`, `Origin`, and `Sec-Fetch-Site` checks (allowing `localhost`, `127.0.0.1`, `[::1]`, and `*.ts.net`), and state-changing `POST` endpoints require the custom `X-Overlord: 1` header to force CORS preflight.
3. **Sandboxed HTML previews (`/view/`)**: Local HTML files opened through the built-in viewer are served with strict sandboxing headers (`Content-Security-Policy` + `X-Frame-Options` / iframe `sandbox` restrictions) so previewed documents cannot access Overlord APIs or exfiltrate data.
4. **File access guards**: File endpoints validate canonical paths, reject unsafe traversal, enforce size limits for text/binary previews, and respect `.gitignore` when listing project trees.
5. **Web Push (VAPID + RFC 8291)**: Push keys and subscriptions are stored locally under `~/.overlord/` with owner-only permissions. Set `OVERLORD_VAPID_SUBJECT` (e.g. `mailto:you@example.com` or `https://your.domain`) if you want a custom VAPID `sub` contact claim instead of the default placeholder.
6. **Zero-panic Rust backend**: `clippy` denies `unwrap`, `expect`, and `panic` in production code paths to prevent remote crashes from malformed inputs.

## Reporting a Vulnerability

If you discover a security issue (for example, a sandbox escape in `/view/`, an origin-check bypass, or a path traversal bug):

- Please report it privately via **GitHub Security Advisories** ("Report a vulnerability" in the repository's Security tab) rather than opening a public issue.
- Include reproduction steps, affected version/commit, and impact.
- We will acknowledge reports promptly and coordinate a fix before public disclosure.
