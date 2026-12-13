import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  filePagePath,
  fileSearch,
  parseDrawerQuery,
  parseFilePage,
  parseFileQuery,
  parseRoute,
  terminalPath,
} from '../web/src/route';
import { fileQuery } from '../web/src/files';
import { mergeVisiblePages, touchWarmPanes } from '../web/src/warm-panes';
import { clampRightPct, clampSideWidth, sidebarMode } from '../web/src/split-pane';
import { summonsSystemKeyboard, viewportLayout } from '../web/src/viewport';
import { FIT, clampZoom, maxZoom, panBy, zoomAt, type Frame } from '../web/src/zoom';

test('terminalPath and parseRoute round-trip host and tmux pane IDs', () => {
  assert.equal(terminalPath('host-a', '%0'), '/t/host-a/0');
  assert.equal(terminalPath('host-b', '%12'), '/t/host-b/12');
  assert.deepEqual(parseRoute('/t/host-a/0'), { host: 'host-a', pane: '%0' });
  assert.deepEqual(parseRoute('/t/host-b/12/'), { host: 'host-b', pane: '%12' });
  assert.deepEqual(parseRoute('/t/host-c/%253'), { host: 'host-c', pane: '%3' });
  assert.equal(parseRoute('/'), null);
  assert.equal(parseRoute('/t/host-a'), null);
  assert.equal(parseRoute('/api/sessions'), null);
});

test('fileSearch and filePagePath name a file the way parseFileQuery and parseFilePage read it', () => {
  const file = { path: '/repo/docs/My Guide.md', line: 0, preview: true };
  assert.deepEqual(parseFileQuery(`?${fileSearch(file)}`), file);
  assert.equal(fileSearch({ path: '/repo/a.ts', line: 40 }), 'file=%2Frepo%2Fa.ts&line=40');
  const page = filePagePath('host a', { path: '/repo/a.ts', line: 40, preview: false });
  assert.equal(page, '/f/host%20a?file=%2Frepo%2Fa.ts&line=40');
  assert.equal(parseFilePage(page.slice(0, page.indexOf('?'))), 'host a');
  assert.deepEqual(parseFileQuery(page.slice(page.indexOf('?'))), { path: '/repo/a.ts', line: 40, preview: false });
});

test('terminalPath, parseFileQuery, and parseDrawerQuery round-trip file and drawer states', () => {
  const fileUrl = terminalPath('host-a', '%2', { path: '/tmp/a.md', line: 12, preview: true });
  assert.equal(fileUrl, '/t/host-a/2?file=%2Ftmp%2Fa.md&line=12&preview=1');
  assert.deepEqual(parseFileQuery(fileUrl.slice(fileUrl.indexOf('?'))), {
    path: '/tmp/a.md',
    line: 12,
    preview: true,
  });

  const dirUrl = terminalPath('host-a', '%2', null, { tab: 'files', dir: 'src/daemon', diff: '' });
  assert.equal(dirUrl, '/t/host-a/2?drawer=files&dir=src%2Fdaemon');
  assert.deepEqual(parseDrawerQuery(dirUrl.slice(dirUrl.indexOf('?'))), {
    tab: 'files',
    dir: 'src/daemon',
    diff: '',
  });

  const diffUrl = terminalPath('host-a', '%2', null, { tab: 'changes', dir: '', diff: 'src/push.rs' });
  assert.equal(diffUrl, '/t/host-a/2?drawer=changes&diff=src%2Fpush.rs');
  assert.deepEqual(parseDrawerQuery(diffUrl.slice(diffUrl.indexOf('?'))), {
    tab: 'changes',
    dir: '',
    diff: 'src/push.rs',
  });
  assert.equal(parseDrawerQuery('?file=/tmp/a.md'), null);
});

test('clampSideWidth and sidebarMode support rail snap, compact, and full desktop layouts', () => {
  assert.equal(clampSideWidth(20, 1440), 40);
  assert.equal(clampSideWidth(109, 1440), 40);
  assert.equal(clampSideWidth(110, 1440), 110);
  assert.equal(clampSideWidth(900, 1440), 760);
  assert.equal(clampSideWidth(700, 920), 600);
  assert.equal(clampSideWidth(480, 1440), 480);
  assert.equal(clampSideWidth(Number.NaN, 1440), 440);
  assert.equal(sidebarMode(null, true), 'full');
  assert.equal(sidebarMode(40, false), 'full');
  assert.equal(sidebarMode(40, true), 'rail');
  assert.equal(sidebarMode(180, true), 'compact');
  assert.equal(sidebarMode(320, true), 'full');
  assert.equal(clampRightPct(Number.NaN, 1200), 50);
  assert.equal(clampRightPct(10, 1200), 25);
  assert.equal(clampRightPct(90, 1200), 75);
  assert.equal(clampRightPct(48.34, 1200), 48.3);
  assert.equal(clampRightPct(10, 600), 43.3);
  assert.equal(clampRightPct(50, 400), 50);
});

test('touchWarmPanes and mergeVisiblePages maintain a bounded LRU pool without duplicates', () => {
  const mk = (pane: string) => ({ host: { name: 'h1', url: 'https://h1.ts.net' }, pane });
  let pool = touchWarmPanes([], mk('%0'), 3);
  pool = touchWarmPanes(pool, mk('%1'), 3);
  pool = touchWarmPanes(pool, mk('%2'), 3);
  pool = touchWarmPanes(pool, mk('%3'), 3);
  assert.deepEqual(
    pool.map((p) => p.pane),
    ['%3', '%2', '%1'],
  );
  pool = touchWarmPanes(pool, mk('%1'), 3);
  assert.deepEqual(
    pool.map((p) => p.pane),
    ['%1', '%3', '%2'],
  );
  const merged = mergeVisiblePages([mk('%3'), mk('%4')], pool);
  assert.deepEqual(
    merged.map((p) => p.pane),
    ['%3', '%4', '%1', '%2'],
  );
});

const phone = { standalone: true, editing: false, fullHeight: 852, height: 752, top: 0 };

test('standalone fills screen despite an underreported idle visual viewport', () => {
  assert.deepEqual(viewportLayout(phone), { height: '100vh', top: '0px', keyboard: false });
  assert.equal(
    viewportLayout({ ...phone, editing: true }).height,
    '100vh',
    'hardware keyboard / focus does not shorten the shell',
  );
});

test('software keyboard uses visual viewport, then restores full screen', () => {
  assert.deepEqual(viewportLayout({ ...phone, editing: true, height: 440, top: 35 }), {
    height: '440px',
    top: '35px',
    keyboard: true,
  });
  assert.equal(viewportLayout({ ...phone, editing: true }).height, '100vh');
  assert.equal(viewportLayout({ ...phone, fullHeight: 393, height: 340 }).height, '100vh', 'landscape idle');
});

test('a field typed into by the on-screen keyboard never shortens the shell', () => {
  // The terminal input keeps focus with inputmode="none"; iOS can leave the visual
  // viewport at its keyboard-up height after the system keyboard has gone.
  const stale = { ...phone, height: 480 };
  assert.equal(summonsSystemKeyboard({ inputMode: 'none' }), false);
  assert.deepEqual(viewportLayout({ ...stale, editing: summonsSystemKeyboard({ inputMode: 'none' }) }), {
    height: '100vh',
    top: '0px',
    keyboard: false,
  });
  assert.equal(summonsSystemKeyboard({ inputMode: '' }), true);
  assert.equal(viewportLayout({ ...stale, editing: summonsSystemKeyboard({ inputMode: 'text' }) }).keyboard, true);
});

test('browser tabs use visible viewport rather than extending behind Safari chrome', () => {
  assert.deepEqual(viewportLayout({ ...phone, standalone: false }), { height: '752px', top: '0px', keyboard: false });
});

test('an image is magnified about the point under the pointer and cannot be lost', () => {
  const frame: Frame = { width: 400, height: 300, image: { width: 400, height: 200 }, max: 8 };
  const at = { x: 100, y: -50 };
  const zoomed = zoomAt(FIT, 2, at, frame);
  assert.deepEqual(zoomed, { scale: 2, x: -100, y: 50 });
  const under = (z: typeof zoomed): { x: number; y: number } => ({
    x: (at.x - z.x) / z.scale,
    y: (at.y - z.y) / z.scale,
  });
  assert.deepEqual(under(zoomed), under(FIT));
  assert.deepEqual(under(zoomAt(zoomed, 1.5, at, frame)), under(FIT));
  assert.equal(zoomAt(zoomed, 100, at, frame).scale, 8);
  assert.deepEqual(zoomAt(zoomed, 0.01, at, frame), FIT);
  assert.deepEqual(zoomAt(FIT, 0.5, at, frame), FIT);
  assert.deepEqual(panBy(zoomed, 1000, 1000, frame), { scale: 2, x: 200, y: 50 });
  assert.deepEqual(panBy(zoomed, -1000, -1000, frame), { scale: 2, x: -200, y: -50 });
  assert.deepEqual(panBy(FIT, 50, 50, frame), FIT, 'a fitted image does not move');
  assert.deepEqual(clampZoom({ scale: 1.2, x: 500, y: 500 }, frame), { scale: 1.2, x: 40, y: 0 });
  assert.equal(maxZoom(1800, 300), 24);
  assert.equal(maxZoom(180, 180), 4);
  assert.equal(maxZoom(100, 0), 4);
  assert.equal(clampZoom({ scale: 9, x: 0, y: 0 }, { ...frame, max: 0 }).scale, 1);
});

test('a file page names a host and no terminal, and asks the host by absolute path alone', () => {
  assert.equal(parseFilePage('/f/host-a'), 'host-a');
  assert.equal(parseFilePage('/f/host%20b/'), 'host b');
  for (const other of ['/f/', '/f', '/f/host-a/0', '/t/host-a/0', '/', '/f/%E0%A4%A'])
    assert.equal(parseFilePage(other), null, other);
  assert.deepEqual(parseFileQuery('?file=%2Fsrv%2Fevidence%2Fx.json&line=12'), {
    path: '/srv/evidence/x.json',
    line: 12,
    preview: false,
  });
  assert.equal(fileQuery('', '/srv/evidence/x.json', true), '/api/file?path=%2Fsrv%2Fevidence%2Fx.json&meta=1');
  assert.equal(fileQuery('%3', 'a b.md'), '/api/file?pane=%253&path=a%20b.md');
});
