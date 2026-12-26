import assert from 'node:assert/strict';
import { spawnSync, type SpawnSyncReturns } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test, type TestContext } from 'node:test';

// The real scripts run in a folder of their own, with a home of their own. Every command that would
// reach another host, the tailnet or the service manager is a stub found first on PATH.
const STUBS: Record<string, string> = {
  hostname: 'echo "$FAKE_HOSTNAME"',
  uname: 'if [ "$1" = -s ]; then echo Darwin; else echo "Darwin arm64"; fi',
  tailscale: `[ "$1" != status ] || printf '%s\\n' '{' '  "Self": {' '    "HostName": "Some MacBook Pro",' '    "DNSName": "laptop.tail.ts.net."' '  },' '  "MagicDNSSuffix": "tail.ts.net"' '}'`,
  // Unloading takes a moment, during which loading is refused.
  launchctl: `echo "$*" >> "$HOME/launchctl.log"
[ "$1" != bootstrap ] || [ -n "$EASY" ] || [ "$(grep -c bootstrap "$HOME/launchctl.log")" -gt 2 ]`,
  // Only a Mac has the real one, which then checks the file.
  plutil: '[ ! -x /usr/bin/plutil ] || exec /usr/bin/plutil "$@"',
  npm: ':',
  cargo: 'echo "$*" >> "$HOME/cargo.log"',
  // A host is a file holding its \`uname -sm\`; without one it is offline. What it receives is kept beside it.
  ssh: `while [ "\${1#-}" != "$1" ]; do [ "$1" = -o ] && shift; shift; done
[ -f "$HOME/hosts/$1" ] || exit 255
if [ "$2" = uname ]; then cat "$HOME/hosts/$1"; else gunzip > "$HOME/hosts/$1.received"; fi`,
};

function put(path: string, text: string, mode = 0o644): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  chmodSync(path, mode);
}

class Sandbox {
  readonly dir = mkdtempSync(join(tmpdir(), 'overlord-scripts-'));
  constructor(t: TestContext, script: string) {
    t.after(() => {
      rmSync(this.dir, { recursive: true, force: true });
    });
    for (const [name, body] of Object.entries(STUBS)) put(this.path('bin', name), `#!/bin/sh\n${body}\n`, 0o755);
    mkdirSync(this.path('app/scripts'), { recursive: true });
    copyFileSync(new URL(`../scripts/${script}`, import.meta.url), this.path('app/scripts', script));
  }
  path(...parts: string[]): string {
    return join(this.dir, ...parts);
  }
  read(...parts: string[]): string | null {
    return existsSync(this.path(...parts)) ? readFileSync(this.path(...parts), 'utf8') : null;
  }
  run(script: string, env: Record<string, string>): SpawnSyncReturns<string> {
    const PATH = `${this.path('bin')}:/usr/bin:/bin`;
    return spawnSync('/bin/sh', [this.path('app/scripts', script)], {
      encoding: 'utf8',
      env: { PATH, HOME: this.path('home'), ...env },
    });
  }
}

function installedArgs(t: TestContext, computer: string, hosts: string): string[] {
  const box = new Sandbox(t, 'install.sh');
  put(box.path('app/overlord'), '#!/bin/sh\n', 0o755);
  mkdirSync(box.path('home'));
  const done = box.run('install.sh', { FAKE_HOSTNAME: computer, OVERLORD_HOSTS: hosts, EASY: '1' });
  assert.equal(done.status, 0, done.stderr);
  assert.match(done.stdout, /https:\/\/laptop\.tail\.ts\.net:7377/);
  const plist = box.read('home/Library/LaunchAgents/dev.overlord.daemon.plist') ?? '';
  const args = plist.slice(plist.indexOf('<array>'), plist.indexOf('</array>'));
  return [...args.matchAll(/<string>([^<]*)<\/string>/g)].map((m) => m[1]!).slice(1);
}

test('install.sh names the daemon as the host list does', (t) => {
  const peer = (name: string): string[] => ['--peer', `${name}=https://${name}.tail.ts.net:7377`];
  const listen = ['--listen', '127.0.0.1:7378'];
  // The computer's own name is not in the list, so the daemon goes by its Tailscale name.
  assert.deepEqual(installedArgs(t, 'Some-MacBook-Pro', 'desk laptop'), [
    'daemon',
    '--name',
    'laptop',
    ...listen,
    ...peer('desk'),
    ...peer('laptop'),
  ]);
  assert.deepEqual(installedArgs(t, 'Laptop', 'desk Laptop'), [
    'daemon',
    '--name',
    'Laptop',
    ...listen,
    ...peer('desk'),
    ...peer('Laptop'),
  ]);
  assert.deepEqual(installedArgs(t, 'Some-MacBook-Pro', ''), [
    'daemon',
    '--name',
    'laptop',
    ...listen,
    ...peer('laptop'),
  ]);
});

function deployBox(t: TestContext, hosts: Record<string, string>): Sandbox {
  const box = new Sandbox(t, 'deploy.sh');
  put(box.path('app/target/release/overlord'), 'arm build', 0o755);
  put(box.path('app/target/x86_64-apple-darwin/release/overlord'), 'intel build', 0o755);
  mkdirSync(box.path('home/hosts'), { recursive: true });
  put(box.path('home/Library/LaunchAgents/dev.overlord.daemon.plist'), 'a plist');
  for (const [name, platform] of Object.entries(hosts)) put(box.path('home/hosts', name), `${platform}\n`);
  return box;
}

test('deploy.sh sends each host the binary for its chip, built once per chip', (t) => {
  const box = deployBox(t, { arm: 'Darwin arm64', intel: 'Darwin x86_64', intel2: 'Darwin x86_64' });
  const done = box.run('deploy.sh', { FAKE_HOSTNAME: 'here', OVERLORD_HOSTS: 'here arm intel intel2' });
  assert.equal(done.status, 0, done.stderr);
  assert.equal(box.read('home/.local/bin/overlord'), 'arm build');
  assert.equal(box.read('home/hosts/arm.received'), 'arm build');
  assert.equal(box.read('home/hosts/intel.received'), 'intel build');
  assert.equal(box.read('home/hosts/intel2.received'), 'intel build');
  assert.equal(box.read('home/cargo.log'), 'build --release\nbuild --release --target x86_64-apple-darwin\n');
});

test('deploy.sh skips a host it cannot reach or build for, serves the others, and fails', (t) => {
  const box = deployBox(t, { arm: 'Darwin arm64', linux: 'Linux x86_64' });
  const done = box.run('deploy.sh', { FAKE_HOSTNAME: 'here', OVERLORD_HOSTS: 'offline linux arm' });
  assert.equal(done.status, 1);
  assert.match(done.stderr, /\[offline\] skipped: cannot connect/);
  assert.match(done.stderr, /\[linux\] skipped: Linux x86_64 needs a binary/);
  assert.equal(box.read('home/hosts/linux.received'), null);
  assert.equal(box.read('home/hosts/arm.received'), 'arm build');
});

test('deploy.sh sends nothing when a binary is missing', (t) => {
  const box = deployBox(t, { arm: 'Darwin arm64', intel: 'Darwin x86_64' });
  rmSync(box.path('app/target/x86_64-apple-darwin'), { recursive: true });
  const done = box.run('deploy.sh', { FAKE_HOSTNAME: 'here', OVERLORD_HOSTS: 'arm intel', OVERLORD_SKIP_BUILD: '1' });
  assert.equal(done.status, 1);
  assert.match(done.stderr, /missing target\/x86_64-apple-darwin\/release\/overlord/);
  assert.equal(box.read('home/hosts/arm.received'), null);
});

test('deploy.sh loads the service again, so macOS accepts the new binary', (t) => {
  const box = deployBox(t, {});
  const env = { FAKE_HOSTNAME: 'here', OVERLORD_HOSTS: 'here' };
  const plist = box.path('home/Library/LaunchAgents/dev.overlord.daemon.plist');
  assert.equal(box.run('deploy.sh', env).status, 0);
  const calls = (box.read('home/launchctl.log') ?? '').trim().split('\n');
  const domain = `gui/${process.getuid?.()}`;
  assert.deepEqual(calls, [
    `bootout ${domain}/dev.overlord.daemon`,
    ...Array.from({ length: 3 }, () => `bootstrap ${domain} ${plist}`),
  ]);
  // A service that could not be loaded again must not be unloaded.
  rmSync(plist);
  const refused = box.run('deploy.sh', env);
  assert.equal(refused.status, 1);
  assert.match(refused.stderr, /run scripts\/install\.sh/);
  assert.equal((box.read('home/launchctl.log') ?? '').trim().split('\n').length, calls.length);
});
