import test from 'node:test';
import assert from 'node:assert/strict';
import {
  accountHosts,
  formatRelativeAge,
  formatResetFull,
  paceLabel,
  parseQuotas,
  quotaHeadroom,
  quotaRows,
  quotaWindow,
  type QuotaAccount,
  type Quotas,
} from '../web/src/quotas';

const NOW = 1_766_200_000_000;

const acct: QuotaAccount = {
  id: 'codex:acct1',
  provider: 'codex',
  windows: [{ label: '5h', remaining: 80, resetsAt: Math.floor(NOW / 1000) + 3 * 3600 }],
  banked: 2,
  bankedExpiresAt: null,
  bankedExpiries: [],
  updatedAt: NOW - 3 * 60_000,
  error: '',
};

test('accountHosts lists only hosts that locally hold the account', () => {
  const byHost: Record<string, Quotas> = {
    m5m: { accounts: [acct], sharedAccounts: [], updatedAt: NOW },
    m2: { accounts: [], sharedAccounts: [acct], updatedAt: NOW },
    m4: { accounts: [acct], sharedAccounts: [], updatedAt: NOW },
  };
  assert.deepEqual(accountHosts(byHost, acct), ['m4', 'm5m']);
  assert.deepEqual(accountHosts(byHost, null), []);
});

test('paceLabel, formatRelativeAge, and formatResetFull format quota details', () => {
  assert.equal(paceLabel({ label: '5h', remaining: 80, resetsAt: Math.floor(NOW / 1000) + 3 * 3600 }, NOW), 'plenty');
  assert.equal(paceLabel({ label: '5h', remaining: 20, resetsAt: Math.floor(NOW / 1000) + 4 * 3600 }, NOW), 'fast');
  assert.equal(formatRelativeAge(NOW - 30_000, NOW), 'just now');
  assert.equal(formatRelativeAge(NOW - 180_000, NOW), '3m ago');
  assert.equal(formatResetFull(Math.floor(NOW / 1000) + 135 * 60, NOW), 'in 2h 15m');
  assert.equal(formatResetFull(Math.floor(NOW / 1000) + 50 * 3600, NOW), 'in 2d 2h');
  assert.equal(formatResetFull(Math.floor(NOW / 1000) - 10, NOW), 'expired');
  assert.equal(formatResetFull(null, NOW), 'reset unknown');
});

test('an account that is no longer used does not hide one that is', () => {
  const at = (id: string, updatedAt: number): QuotaAccount => ({ ...acct, id, updatedAt });
  const old = { ...at('codex:a', NOW - 30 * 86_400_000), windows: [{ label: '5h', remaining: 1, resetsAt: 1 }] };
  const accounts = [old, at('codex:c', NOW), at('codex:b', NOW - 1)];
  const rows = quotaRows([{ accounts, sharedAccounts: [], updatedAt: NOW }], NOW).filter((r) =>
    r.key.startsWith('codex'),
  );
  assert.deepEqual(
    rows.map((r) => r.account?.id),
    ['codex:b', 'codex:c'],
  );
});

test('the latest reading counts, though a refresh failed since', () => {
  const read = (remaining: number, updatedAt: number, error = ''): Quotas => ({
    accounts: [{ ...acct, updatedAt, error, windows: [{ ...acct.windows[0]!, remaining }] }],
    sharedAccounts: [],
    updatedAt,
  });
  const rows = quotaRows([read(90, NOW - 2 * 86_400_000), read(20, NOW - 600_000, 'usage unavailable')], NOW);
  assert.equal(rows.find((r) => r.account)?.account?.windows[0]?.remaining, 20);
});

test('the lowest quota of an Antigravity account shows, whichever models it is for', () => {
  const window = (label: string, remaining: number): Record<string, unknown> => ({ label, remaining, resets_at: 2000 });
  const windows = [window('7d', 90), window('Claude and GPT 7d', 40)];
  const of = (provider: string): QuotaAccount =>
    parseQuotas({ updated_at: 1, accounts: [{ id: 'a', provider, updated_at: 1, windows }], shared_accounts: [] })
      .accounts[0]!;
  assert.equal(quotaWindow(of('google'), '7d', 1000)?.remaining, 40);
  assert.equal(quotaWindow(of('codex'), '7d', 1000)?.remaining, 90, 'a limit of one model is not that of the account');
  assert.notEqual(quotaHeadroom(of('google').windows[1]!, 1000), null);
});
