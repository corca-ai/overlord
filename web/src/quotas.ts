import { HEADROOM_COLORS } from './headroom-colors';
import { record, text, number } from './protocol';
export interface QuotaWindow {
  label: string;
  remaining: number;
  resetsAt: number | null;
}
export interface QuotaAccount {
  id: string;
  provider: string;
  windows: QuotaWindow[];
  banked: number | null;
  bankedExpiresAt: number | null;
  bankedExpiries: (number | null)[];
  updatedAt: number;
  error: string;
}
export interface Quotas {
  accounts: QuotaAccount[];
  sharedAccounts: QuotaAccount[];
  updatedAt: number;
}
function nullableTime(v: unknown): number | null {
  if (v == null) return null;
  const n = number(v);
  if (n < 0) throw Error('invalid quota time');
  return n;
}
function parseQuotaAccounts(value: unknown): QuotaAccount[] {
  if (!Array.isArray(value) || value.length > 32) throw Error('invalid quota accounts');
  return value.map((value): QuotaAccount => {
    const a = record(value);
    if (!Array.isArray(a['windows']) || a['windows'].length > 32) throw Error('invalid quota windows');
    const banked = nullableTime(a['banked']);
    if (banked !== null && !Number.isSafeInteger(banked)) throw Error('invalid banked resets');
    const bankedExpiresAt = nullableTime(a['banked_expires_at'] ?? a['bankedExpiresAt']);
    const expiries = a['banked_expiries'] ?? a['bankedExpiries'] ?? (bankedExpiresAt === null ? [] : [bankedExpiresAt]);
    if (!Array.isArray(expiries) || expiries.length > 1000) throw Error('invalid banked expiries');
    return {
      id: text(a['id']),
      provider: text(a['provider']),
      banked,
      bankedExpiresAt,
      bankedExpiries: expiries.map(nullableTime),
      updatedAt: number(a['updated_at'] ?? a['updatedAt']),
      error: a['error'] == null ? '' : text(a['error']),
      windows: a['windows'].map((value): QuotaWindow => {
        const w = record(value),
          remaining = number(w['remaining']);
        if (remaining < 0 || remaining > 100) throw Error('invalid quota remaining');
        return { label: text(w['label']), remaining, resetsAt: nullableTime(w['resets_at'] ?? w['resetsAt']) };
      }),
    };
  });
}
export function parseQuotas(value: unknown): Quotas {
  const r = record(value);
  return {
    updatedAt: number(r['updated_at'] ?? r['updatedAt']),
    accounts: parseQuotaAccounts(r['accounts']),
    sharedAccounts: parseQuotaAccounts(r['shared_accounts'] ?? r['sharedAccounts'] ?? []),
  };
}
export interface QuotaRow {
  key: string;
  label: string;
  account: QuotaAccount | null;
}
export function codexAccountNumbers(
  snapshots: Readonly<Record<string, Quotas>>,
  now = Date.now(),
): Record<string, number> {
  const numbers = new Map<string, number>();
  for (const row of quotaRows(Object.values(snapshots), now))
    if (row.key.startsWith('codex:') && row.account) numbers.set(row.account.id, Number(row.key.split(':')[1]) + 1);
  const hosts: Record<string, number> = {};
  for (const [host, snapshot] of Object.entries(snapshots)) {
    const accounts = snapshot.accounts.filter((a) => a.provider === 'codex');
    if (accounts.length !== 1) continue;
    const account = numbers.get(accounts[0]!.id);
    if (account !== undefined) hosts[host] = account;
  }
  return hosts;
}
const QUOTA_PROVIDERS = [
  ['codex', 'Codex', 2],
  ['claude', 'Claude', 1],
  ['google', 'Google', 1],
  ['go', 'Go', 1],
] as const;

function collectLatestAccounts(
  snapshots: readonly Quotas[],
  compare: (a: QuotaAccount, b: QuotaAccount) => number,
): QuotaAccount[] {
  const accounts = new Map<string, QuotaAccount>();
  for (const snapshot of snapshots)
    for (const a of [...snapshot.accounts, ...snapshot.sharedAccounts]) {
      if (!QUOTA_PROVIDERS.some(([provider]) => provider === a.provider)) continue;
      const old = accounts.get(a.id);
      if (!old || compare(a, old) < 0) accounts.set(a.id, a);
    }
  return [...accounts.values()];
}

function providerQuotaRows(
  accounts: readonly QuotaAccount[],
  [provider, label, count]: (typeof QUOTA_PROVIDERS)[number],
  compare: (a: QuotaAccount, b: QuotaAccount) => number,
): QuotaRow[] {
  // The best ones, and of those each at its own place, whichever was read last.
  const found = accounts
    .filter((a) => a.provider === provider)
    .sort(compare)
    .slice(0, count)
    .sort((a, b) => a.id.localeCompare(b.id));
  const rows: QuotaRow[] = [];
  for (let i = 0; i < count; i++)
    rows.push({
      key: provider + ':' + i,
      label: label + (count > 1 ? ' ' + (i + 1) : ''),
      account: found[i] ?? null,
    });
  return rows;
}

export function quotaRows(snapshots: readonly Quotas[], now = Date.now()): QuotaRow[] {
  const usable = (a: QuotaAccount): boolean => a.windows.some((w) => w.resetsAt === null || w.resetsAt * 1000 > now);
  const compare = (a: QuotaAccount, b: QuotaAccount): number =>
    Number(usable(b)) - Number(usable(a)) ||
    // A reading that is kept after a failed refresh may still be the latest one.
    (usable(a) ? 0 : Number(!!a.error) - Number(!!b.error)) ||
    b.updatedAt - a.updatedAt;
  const accounts = collectLatestAccounts(snapshots, compare);
  // The configured subscriptions are two Codex accounts and one of each other provider.
  // Prefer fresh successful readings when the same subscription is logged in on several hosts.
  return QUOTA_PROVIDERS.flatMap((spec) => providerQuotaRows(accounts, spec, compare));
}
function formatSingleDecimal(value: number, unit: 'h' | 'd', ceil = false): string {
  const tenths = ceil ? Math.ceil(value * 10) : Math.floor(value * 10);
  if (tenths < 100) return `${(tenths / 10).toFixed(1)}${unit}`;
  return `${ceil ? Math.ceil(value) : Math.floor(value)}${unit}`;
}
export function resetIn(seconds: number | null, now: number): string {
  if (seconds === null) return '–';
  const hours = Math.max(0, (seconds * 1000 - now) / 3600000);
  if (hours <= 2) return `${Math.ceil(hours * 60)}m`;
  if (hours <= 48) return formatSingleDecimal(hours, 'h');
  return formatSingleDecimal(hours / 24, 'd');
}
export function quotaSummary(a: QuotaAccount | null, now: number): string {
  if (!a) return 'not connected';
  const available = a.windows.filter((w) => w.resetsAt === null || w.resetsAt * 1000 > now);
  if (!available.length) return a.error === 'login required' ? 'login required' : a.error || 'refresh pending';
  return available.map((w) => `${w.label} ${Math.floor(w.remaining)}% ↻ ${resetIn(w.resetsAt, now)}`).join(' · ');
}
export function expiresIn(seconds: number | null, now: number): string {
  if (seconds === null) return '–';
  const hours = Math.max(0, (seconds * 1000 - now) / 3600000);
  if (hours <= 72) return formatSingleDecimal(hours, 'h', true);
  return formatSingleDecimal(hours / 24, 'd');
}
export function quotaWindow(a: QuotaAccount | null, label: string, now: number): QuotaWindow | null {
  // Antigravity counts some models apart, with their name before the period. What is lowest shows.
  const named = (w: QuotaWindow): boolean =>
    w.label === label || (a?.provider === 'google' && w.label.endsWith(` ${label}`));
  return (
    a?.windows
      .filter((w) => named(w) && (w.resetsAt === null || w.resetsAt * 1000 > now))
      .reduce<QuotaWindow | null>((best, w) => (!best || w.remaining < best.remaining ? w : best), null) ?? null
  );
}
export function bankedText(a: QuotaAccount | null, now: number): string {
  if (a?.banked == null) return '–';
  if (a.banked === 0) return '–';
  const dates = a.bankedExpiries.slice(0, a.banked).map((t) => expiresIn(t, now));
  if (dates.length < a.banked) dates.push('–');
  return dates.join(', ');
}
// Compare remaining allowance with the fraction of its quota period still ahead.
// Equal amounts over a shorter wait are more plentiful. A month follows the
// reset's calendar/billing anniversary instead of treating every month as 30 days.
export function quotaHeadroom(window: QuotaWindow, now: number): number | null {
  if (window.resetsAt === null || window.resetsAt * 1000 <= now) return null;
  let period = /\b5h$/.test(window.label) ? 5 * 3600000 : /\b7d$/.test(window.label) ? 7 * 86400000 : 0;
  if (window.label === 'month') {
    const end = new Date(window.resetsAt * 1000),
      start = new Date(end),
      day = end.getUTCDate();
    start.setUTCDate(1);
    start.setUTCMonth(start.getUTCMonth() - 1);
    const last = new Date(Date.UTC(start.getUTCFullYear(), start.getUTCMonth() + 1, 0)).getUTCDate();
    start.setUTCDate(Math.min(day, last));
    period = end.getTime() - start.getTime();
  }
  if (!period) return null;
  return ((window.remaining / 100) * period) / Math.max(60000, window.resetsAt * 1000 - now);
}
// Three-step diverging pace indicator (constant-L OKLCH RdBu) centered at headroom = 1.0:
// burning fast (< 0.8), on pace (0.8..1.25), under-using (> 1.25).
export function nextQuotaPollAt(data: Quotas, now: number): number {
  if (data.updatedAt === 0) return now + 5000;
  let next = now + 600_000;
  for (const account of data.accounts) {
    for (const w of account.windows) {
      if (w.resetsAt === null || w.resetsAt <= 0) continue;
      const resetMs = w.resetsAt * 1000;
      if (resetMs <= now) return now + 60_000;
      next = Math.min(next, resetMs + 5000);
    }
  }
  return next;
}
export function quotaColors(_windows: readonly QuotaWindow[], now: number): (window: QuotaWindow) => string {
  return (window) => {
    const score = quotaHeadroom(window, now);
    if (score === null) return 'var(--dim)';
    if (score < 0.8) return HEADROOM_COLORS.low;
    if (score > 1.25) return HEADROOM_COLORS.high;
    return HEADROOM_COLORS.normal;
  };
}

export function accountHosts(
  byHost: Readonly<Record<string, Quotas>> | undefined,
  account: QuotaAccount | null,
): string[] {
  if (!byHost || !account) return [];
  return Object.entries(byHost)
    .filter(([, snapshot]) => snapshot.accounts.some((a) => a.id === account.id))
    .map(([host]) => host)
    .sort((a, b) => a.localeCompare(b));
}

export function paceLabel(window: QuotaWindow, now: number): string {
  const score = quotaHeadroom(window, now);
  if (score === null) return '';
  if (score < 0.8) return 'fast';
  if (score > 1.25) return 'plenty';
  return 'on pace';
}

export function formatRelativeAge(updatedAt: number, now: number): string {
  if (updatedAt <= 0) return 'never';
  const secs = Math.max(0, Math.floor((now - updatedAt) / 1000));
  if (secs < 60) return 'just now';
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.floor(hours / 24)}d ago`;
}

export function formatResetFull(seconds: number | null, now: number): string {
  if (seconds === null) return 'reset unknown';
  const diffMs = seconds * 1000 - now;
  if (diffMs <= 0) return 'expired';
  const totalMins = Math.ceil(diffMs / 60_000);
  if (totalMins < 60) return `in ${totalMins}m`;
  const totalHours = Math.floor(totalMins / 60);
  const remMins = totalMins % 60;
  if (totalHours < 48) return remMins > 0 ? `in ${totalHours}h ${remMins}m` : `in ${totalHours}h`;
  const days = Math.floor(totalHours / 24);
  const remHours = totalHours % 24;
  return remHours > 0 ? `in ${days}d ${remHours}h` : `in ${days}d`;
}
