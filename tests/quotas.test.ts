import test from 'node:test';
import assert from 'node:assert/strict';
import {
  accountHosts,
  formatRelativeAge,
  formatResetFull,
  paceLabel,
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
