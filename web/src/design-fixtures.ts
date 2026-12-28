// Realistic, privacy-safe fixtures for the development-only Design Atlas.
import type { Shown } from './files';
import type { Metrics } from './metrics';
import type { Peer, Session } from './protocol';
import type { Quotas } from './quotas';
import { DEFAULT_SETTINGS, type AppSettings } from './settings';
import { buildArcGeometry, type ArcMenuGeometry } from './vkb-arc-menu';

export const ATLAS_NOW = Date.UTC(2026, 5, 1, 14, 30, 0);

export const ATLAS_PEERS: readonly Peer[] = [
  { name: 'mac-studio', url: '' },
  { name: 'macbook-pro', url: '' },
  { name: 'mac-mini', url: '' },
];

function makeSession(partial: Partial<Session> & Pick<Session, 'pane' | 'agent' | 'cwd' | 'state'>): Session {
  return {
    target: 'work:0.0',
    tmuxSession: 'work',
    windowIndex: '0',
    windowName: 'main',
    paneIndex: '0',
    branch: 'main',
    position: { top: 0, left: 0 },
    state_at: ATLAS_NOW - 180_000,
    state_approx: false,
    task: { started_at: ATLAS_NOW - 245_000, finished_at: ATLAS_NOW - 12_000 },
    latestRequest: '',
    latestResponse: '',
    activity: '',
    pendingQuestions: 0,
    headless: false,
    recentLinks: [],
    unseen: false,
    tool: '',
    message: '',
    name: '',
    project: '',
    nameDuplicate: false,
    labelProblem: '',
    unread: 0,
    waiting: false,
    ...partial,
  };
}

export interface AtlasRow {
  h: Peer;
  s: Session;
  live: boolean;
}

export const ATLAS_ROWS: readonly AtlasRow[] = [
  {
    h: ATLAS_PEERS[0]!,
    live: true,
    s: makeSession({
      pane: '%1',
      agent: 'claude',
      cwd: '/Users/dev/projects/overlord',
      branch: 'feat/design-atlas',
      state: 'working',
      task: { started_at: ATLAS_NOW - 48_000, finished_at: null },
      latestRequest: 'Add Design Atlas page and capture screenshots for README',
      activity: 'Editing web/src/DesignAtlas.svelte · running svelte-check',
    }),
  },
  {
    h: ATLAS_PEERS[0]!,
    live: true,
    s: makeSession({
      pane: '%2',
      windowIndex: '1',
      agent: 'codex',
      cwd: '/Users/dev/projects/runtime-core',
      branch: 'fix/lease-timeout',
      state: 'needs_you',
      pendingQuestions: 1,
      latestRequest: 'Verify tmux resize lease cleanup on dropped SSE connections',
      activity: 'Approve running cargo test --release on workspace?',
    }),
  },
  {
    h: ATLAS_PEERS[0]!,
    live: true,
    s: makeSession({
      pane: '%3',
      windowIndex: '2',
      agent: 'agy',
      cwd: '/Users/dev/projects/docs-site',
      branch: 'main',
      state: 'idle',
      unseen: true,
      latestRequest: 'Audit Web Push encryption headers for Apple APNs',
      latestResponse: 'Updated VAPID subject claim and verified 95 unit tests pass.',
    }),
  },
  {
    h: ATLAS_PEERS[1]!,
    live: true,
    s: makeSession({
      pane: '%4',
      agent: 'pi',
      cwd: '/Users/dev/projects/shader-lab',
      branch: 'oklch-palette',
      state: 'idle',
      latestRequest: 'Convert remaining hex tokens to perceptual OKLCH values',
      latestResponse: 'All 14 stylesheets converted with zero contrast regressions.',
    }),
  },
  {
    h: ATLAS_PEERS[1]!,
    live: true,
    s: makeSession({
      pane: '%5',
      windowIndex: '1',
      agent: 'shell',
      cwd: '/Users/dev/projects/overlord',
      branch: 'main',
      windowName: 'cargo watch -x test',
      state: 'idle',
      task: null,
    }),
  },
];

function makeMetrics(baseCpu: number, baseGpu: number, baseMem: number, freeGB: number): Metrics {
  const samples = Array.from({ length: 120 }, (_, i) => {
    const wave = Math.sin(i * 0.17) * 14 + Math.cos(i * 0.07) * 9;
    return {
      seq: i + 1,
      at: ATLAS_NOW - (119 - i) * 30_000,
      cpu: Math.max(4, Math.min(95, Math.round(baseCpu + wave))),
      gpu: Math.max(2, Math.min(92, Math.round(baseGpu + wave * 0.8))),
      mem: Math.max(20, Math.min(90, Math.round(baseMem + Math.sin(i * 0.05) * 4))),
    };
  });
  return { disk: { available: freeGB * 1e9, total: 1e12 }, capacity: 720, memTotal: 64 * 1024 * 1024 * 1024, samples };
}

export const ATLAS_METRICS: Readonly<Record<string, Metrics>> = {
  'mac-studio': makeMetrics(42, 28, 61, 642),
  'macbook-pro': makeMetrics(24, 15, 48, 86),
  'mac-mini': makeMetrics(12, 8, 35, 238),
};

export const ATLAS_QUOTAS: readonly Quotas[] = [
  {
    updatedAt: ATLAS_NOW - 120_000,
    sharedAccounts: [],
    accounts: [
      {
        id: 'claude-pro',
        provider: 'claude',
        windows: [
          { label: '5h', remaining: 76, resetsAt: Math.floor((ATLAS_NOW + 2.4 * 3600_000) / 1000) },
          { label: '7d', remaining: 64, resetsAt: Math.floor((ATLAS_NOW + 4 * 86400_000) / 1000) },
        ],
        banked: null,
        bankedExpiresAt: null,
        bankedExpiries: [],
        updatedAt: ATLAS_NOW - 120_000,
        error: '',
      },
      {
        id: 'codex-1',
        provider: 'codex',
        windows: [
          { label: '5h', remaining: 88, resetsAt: Math.floor((ATLAS_NOW + 3.8 * 3600_000) / 1000) },
          { label: '7d', remaining: 52, resetsAt: Math.floor((ATLAS_NOW + 2.2 * 86400_000) / 1000) },
        ],
        banked: null,
        bankedExpiresAt: null,
        bankedExpiries: [],
        updatedAt: ATLAS_NOW - 120_000,
        error: '',
      },
      {
        id: 'agy-main',
        provider: 'google',
        windows: [
          { label: '5h', remaining: 91, resetsAt: Math.floor((ATLAS_NOW + 4.1 * 3600_000) / 1000) },
          { label: '7d', remaining: 79, resetsAt: Math.floor((ATLAS_NOW + 5 * 86400_000) / 1000) },
        ],
        banked: 3,
        bankedExpiresAt: Math.floor((ATLAS_NOW + 18 * 3600_000) / 1000),
        bankedExpiries: [Math.floor((ATLAS_NOW + 18 * 3600_000) / 1000)],
        updatedAt: ATLAS_NOW - 120_000,
        error: '',
      },
    ],
  },
];

const SAMPLE_MD = `# Release Checklist

Overlord streams terminal snapshots with adaptive columns and renders inline math like $E = mc^2$ cleanly.

## Quality Gates

| Layer | Check | Limit |
| :--- | :--- | ---: |
| TypeScript | \`oxlint\` + \`tsrs\` | 30 lines / fn |
| Svelte | \`svelte-check\` | 600 lines / file |
| Rust | \`clippy -D warnings\` | 0 \`unwrap()\` |

- [x] Peer-to-peer multi-host polling
- [x] Sandboxed \`/view/\` HTML previews
- [x] Web Push (VAPID + \`aes128gcm\`)
`;

export const ATLAS_MARKDOWN_SHOWN: Shown = {
  title: 'RELEASE.md',
  detail: '482 B',
  path: '/Users/dev/projects/overlord/RELEASE.md',
  view: 'markdown',
  status: 'ready',
  note: '',
  src: 'atlas://markdown',
  blob: null,
  text: SAMPLE_MD,
  line: 0,
  tab: false,
  bottom: false,
};

const SAMPLE_RS = `//! Persistent UI, terminal, and editor typography settings.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub ui_scale: f64,
    pub term_font_size: u32,
    pub term_line_height: f64,
    pub editor_font_size: u32,
    pub editor_line_height: f64,
}
`;

export const ATLAS_CODE_SHOWN: Shown = {
  title: 'settings.rs',
  detail: '318 B',
  path: '/Users/dev/projects/overlord/src/settings.rs',
  view: 'code',
  status: 'ready',
  note: '',
  src: 'atlas://code',
  blob: null,
  text: SAMPLE_RS,
  line: 4,
  tab: false,
  bottom: false,
};

export const ATLAS_SETTINGS: AppSettings = { ...DEFAULT_SETTINGS };

export const ATLAS_ARC_GEO: ArcMenuGeometry = buildArcGeometry({ x: 218, y: 448 }, (96 * Math.PI) / 180, 'right', 390);
export const ATLAS_ARC_LEFT_GEO: ArcMenuGeometry = buildArcGeometry(
  { x: 162, y: 448 },
  (84 * Math.PI) / 180,
  'left',
  390,
);

const SAMPLE_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Overlord Status Card</title>
  <style>
    body { margin: 0; padding: 20px; font-family: ui-monospace, monospace; background: oklch(0.155 0.008 250); color: oklch(0.925 0.008 250); }
    .card { padding: 16px; border-radius: 10px; background: oklch(0.205 0.011 250); border: 1px solid oklch(0.32 0.015 250); }
    h1 { margin: 0 0 8px; font-size: 16px; }
    p { margin: 0 0 14px; font-size: 12px; color: oklch(0.75 0.01 250); line-height: 1.5; }
    .actions { display: flex; gap: 8px; }
    button { border: 0; border-radius: 6px; padding: 6px 12px; font: 600 12px/1 ui-monospace, monospace; cursor: pointer; }
    .primary { background: oklch(0.56 0.16 250); color: oklch(0.98 0.005 250); }
    .ghost { background: oklch(0.26 0.013 250); color: oklch(0.86 0.01 250); }
  </style>
</head>
<body>
  <main class="card" id="status-card">
    <h1 class="title">Mesh Deployment Ready</h1>
    <p class="summary">Click the inspect icon below (or press Cmd+Shift+I) and click any element to copy its agent-ready reference.</p>
    <div class="actions">
      <button type="button" class="primary" id="deploy-btn">Deploy all hosts</button>
      <button type="button" class="ghost">Inspect logs</button>
    </div>
  </main>
</body>
</html>`;

export const ATLAS_HTML_SHOWN: Shown = {
  title: 'status.html',
  detail: '1.1 KB',
  path: '/Users/dev/projects/overlord/docs/status.html',
  view: 'html',
  status: 'ready',
  note: '',
  src: 'atlas://html',
  blob: null,
  text: SAMPLE_HTML,
  line: 0,
  tab: false,
  bottom: false,
};

interface TokenGroup {
  title: string;
  /** The rule that generates the group; color.css implements it. */
  rule: string;
  /** Smallest OKLab distance allowed between any two tokens here; about 0.02 is just noticeable. */
  minDistance: number;
  /** `raised` surfaces may coincide by day, when `--raised` draws their edge instead. */
  tokens: readonly { name: string; role: string; raised?: true }[];
}

export const ATLAS_TOKEN_GROUPS: readonly TokenGroup[] = [
  {
    title: 'Surfaces and lines',
    rule: 'Raised toward light, pressed toward ink',
    minDistance: 0.02,
    tokens: [
      { name: '--sunken', role: 'Well, switch track' },
      { name: '--ground', role: 'Terminal, reading' },
      { name: '--bg', role: 'App background' },
      { name: '--row', role: 'Row', raised: true },
      { name: '--surface', role: 'Control', raised: true },
      { name: '--line', role: 'Hairline divider' },
      { name: '--surface-hi', role: 'Hover, elevated', raised: true },
      { name: '--surface-press', role: 'Pressed' },
      { name: '--line-strong', role: 'Frame border' },
    ],
  },
  {
    title: 'Ink',
    rule: 'Each step fades lightness ×0.83',
    minDistance: 0.05,
    tokens: [
      { name: '--fg', role: 'Primary' },
      { name: '--fg-soft', role: 'Reading text' },
      { name: '--fg-muted', role: 'Supporting' },
      { name: '--dim', role: 'Secondary' },
      { name: '--faint', role: 'Decorative' },
    ],
  },
  {
    title: 'Signals',
    rule: 'One strength, turned to another hue',
    minDistance: 0.08,
    tokens: [
      { name: '--work', role: 'Active, focus' },
      { name: '--ind-check', role: 'Unread' },
      { name: '--ind-work', role: 'Working' },
      { name: '--need', role: 'Needs you' },
      { name: '--err', role: 'Error, offline' },
    ],
  },
  {
    title: 'Signal roles',
    rule: 'One hue at six strengths',
    minDistance: 0.05,
    tokens: [
      { name: '--accent-ink', role: 'Text on a wash' },
      { name: '--accent-solid', role: 'Badge, primary fill' },
      { name: '--accent-strong', role: 'Pressed key' },
      { name: '--accent-bg-press', role: 'Quiet button, pressed' },
      { name: '--accent-bg', role: 'Quiet button' },
      { name: '--accent-wash', role: 'Selected row' },
    ],
  },
  {
    title: 'Agents',
    rule: 'A quarter turn apart',
    minDistance: 0.08,
    tokens: [
      { name: '--agent-claude', role: 'Claude Code' },
      { name: '--agent-codex', role: 'Codex CLI' },
      { name: '--agent-agy', role: 'Antigravity' },
      { name: '--agent-pi', role: 'Pi' },
    ],
  },
  {
    title: 'Syntax',
    rule: 'An eighth turn apart',
    minDistance: 0.09,
    tokens: [
      { name: '--syntax-keyword', role: 'Keyword' },
      { name: '--syntax-meta', role: 'Metadata' },
      { name: '--syntax-tag', role: 'Tag' },
      { name: '--syntax-number', role: 'Number, constant' },
      { name: '--syntax-type', role: 'Type' },
      { name: '--syntax-string', role: 'String' },
      { name: '--syntax-property', role: 'Property' },
      { name: '--syntax-function', role: 'Function' },
    ],
  },
];

export const ATLAS_FLIP_SAMPLES: readonly string[] = [
  'Streaming live terminal snapshots over HTTP/2 SSE with zero background polling when idle',
  'Running cargo test --release · 100 passed, 0 failed in 1.18s',
  'Updated VAPID subject claim and verified Web Push aes128gcm encryption',
];
