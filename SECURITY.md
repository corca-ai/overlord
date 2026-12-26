# Security Policy

## Threat Model & Deployment Boundary

Overlord is designed to run **exclusively inside a private network** — specifically bound to `127.0.0.1` and exposed to your own devices via [`tailscale serve`](https://tailscale.com/kb/1312/serve).

- **No built-in user authentication**: Overlord relies on your tailnet (Tailscale identity and ACLs) to authenticate who can reach the daemon.
- **Do NOT expose Overlord to the public internet** (e.g. via `tailscale funnel`, port forwarding, or an unauthenticated reverse proxy). Anyone who can reach the daemon can inspect and send keystrokes to your `tmux` sessions and read/edit files accessible to the daemon user.

## Built-in Mitigations

Even within a tailnet, Overlord applies defense-in-depth protections:

1. **Loopback binding by default**: The server binds to `127.0.0.1:7378` (`OVERLORD_LOCAL_PORT` overrides the local port, exposed via `tailscale serve --https=7377`).
2. **Origin, Host & CORS guards**: Every API request enforces `Host`, `Origin`, and `Sec-Fetch-Site` checks (allowing `localhost`, `127.0.0.1`, `[::1]`, and `*.ts.net`), and state-changing `POST` endpoints require the custom `X-Overlord: 1` header to force CORS preflight.
3. **Sandboxed HTML previews (`/view/`)**: Local HTML files opened through the built-in viewer are served with strict sandboxing headers (`Content-Security-Policy` + `X-Frame-Options` / iframe `sandbox` restrictions) so previewed documents cannot access Overlord APIs or read other files on the host: their scripts can make no requests of their own (`connect-src 'none'`, so a page that loads its data with `fetch` shows none), and only scripts and stylesheets are readable to them across origins, not images or data. A document can still load scripts, styles and images from other sites, and can send its own content out that way.
4. **File access guards**: File endpoints validate canonical paths, reject unsafe traversal, enforce size limits for text/binary previews, and leave out what `.gitignore` names when searching a repository, unless nothing else matches. Looking at a repository's changes starts no file monitor, external diff, or text converter that its Git settings name; content filters such as Git LFS still run. Source and configuration files outside the pane's directory are refused when their path has a hidden component (`~/.ssh`, `~/.codex/auth.json`); `OVERLORD_FILE_ROOTS` (absolute directories, separated like `PATH`, none by default) lists directories under which they are served anyway, for example an agent's log directory under `~/.cache`. Paths and roots are compared in canonical form, so a symlink inside a root does not reach outside it. A file can also be addressed without a terminal (`/f/<host>?file=<absolute path>`, `GET /api/file?path=` with no `pane`). This reaches no file that naming any pane did not already reach: an absolute path was never bounded by the pane's directory, only checked to belong to this host's tmux server. It reaches fewer: only absolute paths are accepted, the address is read-only, and with no pane there is no project directory whose hidden paths are exempt, so a guarded file on a hidden path is served only under `OVERLORD_FILE_ROOTS`. The request guards (items 2, 7 and 8) apply as to every other route.
5. **Pasted images**: `POST /api/image` stores only bytes that start as a PNG, JPEG, GIF, or WebP (32 MiB at most), under a name the daemon chooses, in `/tmp/overlord-<uid>/`. The folder and files are owner-only; a folder that is a symlink, belongs to someone else, or is open to others is refused. Images older than three days are removed when the next one arrives.
6. **Web Push (VAPID + RFC 8291)**: Push keys and subscriptions are stored locally under `~/.overlord/` with owner-only permissions. Set `OVERLORD_VAPID_SUBJECT` (e.g. `mailto:you@example.com` or `https://your.domain`) if you want a custom VAPID `sub` contact claim instead of the default placeholder.
7. **Local peer check (Linux)**: A loopback connection is served only when the connecting socket belongs to the daemon's own user or to the `tailscale serve` proxy (the owner of `/run/tailscale/tailscaled.sock`, or `OVERLORD_PROXY_UID`); the owner is read from `/proc/net/tcp`. Other local users get `403`, so a shared machine's other accounts cannot read or type into your panes through the port. A request the proxy forwards for a client on this same machine is refused as well: `tailscale serve` attaches the machine owner's login to every connection that starts on the machine, whichever account opened it, so the proxy's `X-Forwarded-For` (which it sets itself and never copies from the client) must name another node of the tailnet: an address in Tailscale's ranges (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`) that is not one of this machine's own. Every other source is refused, which covers a container or virtual machine on this machine (its address cannot be bound here, so it would otherwise read as another machine) and a request from the proxy's user that carries no `X-Forwarded-For` at all. The check fails closed: a tailnet that hands out addresses outside those two ranges is refused, as is `tailscale serve` in a mode that forwards TCP without adding the header. On the machine itself, use the loopback address.
8. **Tailnet login allowlist (optional)**: With `OVERLORD_ALLOWED_LOGINS` set (space- or comma-separated logins), a request forwarded by the proxy is served only when its `Tailscale-User-Login` header names one of them, which also refuses tagged devices because they carry no login. Peer daemons polling each other through `tailscale serve` are subject to the same rule.
9. **Zero-panic Rust backend**: `clippy` denies `unwrap`, `expect`, and `panic` in production code paths to prevent remote crashes from malformed inputs.
10. **What a browser keeps**: The dashboard stores its settings, the last session list and, for up to 14 days, edits of files that were not saved yet in the browser's `localStorage`, readable to whoever uses that browser profile. Saving or discarding an edit removes it.

### Limits of the peer check and login allowlist

- **Not a boundary against the daemon's own OS user**: anything running as that user can reach the port, send any header, and control `tmux` directly anyway.
- **`root` is trusted**: it normally runs the proxy, and can read every pane regardless. Its own requests to the loopback port are nevertheless refused on Linux, because they come from the proxy's user without the proxy's headers; a daemon whose proxy runs as the daemon's own user (`OVERLORD_PROXY_UID`) refuses that user's direct loopback requests for the same reason.
- **macOS has no peer check**: the system publishes no socket-owner table, so every local user can still reach the loopback port there. The login allowlist applies on macOS only to requests that carry `Tailscale-User-Login`; a request without the header is treated as local, so tagged devices are not refused.
- **Loopback only**: connections arriving on a non-loopback address (a daemon deliberately bound elsewhere) are not classified.
- **The header is trusted from the proxy alone**: `tailscale serve` sets it itself, and on Linux no other local user can deliver it.

## Reporting a Vulnerability

If you discover a security issue (for example, a sandbox escape in `/view/`, an origin-check bypass, or a path traversal bug):

- Please report it privately via **GitHub Security Advisories** ("Report a vulnerability" in the repository's Security tab) rather than opening a public issue.
- Include reproduction steps, affected version/commit, and impact.
- We will acknowledge reports promptly and coordinate a fix before public disclosure.
