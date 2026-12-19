import test from 'node:test';
import assert from 'node:assert/strict';
import type { RecentLink } from '../web/src/protocol';
import {
  clampMenuPosition,
  countDuplicateBases,
  formatChipLabel,
  formatInsertedTarget,
  formatSubPath,
  isPointInDropTarget,
  matchesLinkQuery,
  mergeRailLinks,
  partitionLinks,
  togglePinnedLink,
} from '../web/src/recent-links';

const fileA: RecentLink = { kind: 'file', target: '/Users/alice/app/src/index.ts', currentTurn: true };
const fileB: RecentLink = { kind: 'file', target: '/Users/alice/app/web/index.ts' };
const urlA: RecentLink = { kind: 'url', target: 'https://example.com/docs/guide/getting-started' };

test('togglePinnedLink pins new items at front and unpins existing items', () => {
  const first = togglePinnedLink([], fileA);
  assert.deepEqual(first, [{ kind: 'file', target: fileA.target }]);

  const second = togglePinnedLink(first, urlA);
  assert.deepEqual(second, [
    { kind: 'url', target: urlA.target },
    { kind: 'file', target: fileA.target },
  ]);

  const unpinned = togglePinnedLink(second, fileA);
  assert.deepEqual(unpinned, [{ kind: 'url', target: urlA.target }]);
});

test('mergeRailLinks places pinned items first, deduplicates, and preserves currentTurn', () => {
  const merged = mergeRailLinks([{ kind: 'file', target: fileA.target }], [fileB, fileA, urlA]);
  assert.deepEqual(merged, [
    { kind: 'file', target: fileA.target, currentTurn: true, pinned: true },
    { kind: 'file', target: fileB.target, pinned: false },
    { kind: 'url', target: urlA.target, pinned: false },
  ]);
});

test('matchesLinkQuery and partitionLinks support multi-token case-insensitive search', () => {
  assert.equal(matchesLinkQuery(fileA, ''), true);
  assert.equal(matchesLinkQuery(fileA, 'SRC index'), true);
  assert.equal(matchesLinkQuery(fileA, 'web index'), false);
  assert.equal(matchesLinkQuery(urlA, 'example guide'), true);

  const part = partitionLinks([{ kind: 'file', target: fileA.target }], [fileB, fileA, urlA], 'index');
  assert.equal(part.pinned.length, 1);
  assert.equal(part.pinned[0]?.target, fileA.target);
  assert.equal(part.recent.length, 1);
  assert.equal(part.recent[0]?.target, fileB.target);
});

test('formatChipLabel and formatSubPath disambiguate duplicate basenames and shorten URLs', () => {
  const dup = countDuplicateBases([fileA, fileB, urlA]);
  assert.equal(formatChipLabel(fileA, dup), 'src/index.ts');
  assert.equal(formatChipLabel(fileB, dup), 'web/index.ts');
  assert.equal(formatChipLabel(urlA, dup), 'example.com/…/guide/getting-started');
  assert.equal(formatSubPath(fileA), '/Users/alice/app/src');
  assert.equal(formatSubPath(urlA), 'example.com/docs/guide/getting-started');
});

test('formatInsertedTarget quotes paths with whitespace and appends a space', () => {
  assert.equal(formatInsertedTarget('web/src/Detail.svelte'), 'web/src/Detail.svelte ');
  assert.equal(formatInsertedTarget('docs/Coding standard.md'), "'docs/Coding standard.md' ");
  assert.equal(formatInsertedTarget("a'b c.txt"), "'a'\\''b c.txt' ");
});

test('isPointInDropTarget and clampMenuPosition bound drop zones and context menu', () => {
  const rect = { left: 0, right: 390, top: 600, bottom: 844 };
  assert.equal(isPointInDropTarget(100, 620, rect), true);
  assert.equal(isPointInDropTarget(100, 594, rect, 8), true);
  assert.equal(isPointInDropTarget(100, 580, rect, 8), false);

  const clamped = clampMenuPosition(10, 50, 390, 844);
  assert.equal(clamped.left, 8);
  assert.equal(clamped.top, 60);
});
