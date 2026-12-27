import assert from 'node:assert/strict';
import { test } from 'node:test';
import { plainPreview, taskTime } from '../web/src/format';
import { api, parseSessions, parseSnapshot } from '../web/src/protocol';

const baseRow = { pane: '%1', target: 'main:0.1', agent: 'codex', cwd: '/project', state: 'working' };
const baseScreen = { pane: '%1', width: 95, height: 24, text: '', mouse: false, mode: '' };

test('cursor coordinates survive live/polling parsing; invalid cursor positions are rejected', () => {
  assert.deepEqual(parseSnapshot({ ...baseScreen, cursor: { x: 94, y: 23, visible: true } }).cursor, {
    x: 94,
    y: 23,
    visible: true,
  });
  assert.deepEqual(parseSnapshot({ ...baseScreen, mode: 'copy-mode', cursor: { x: 5, y: 2, visible: true } }).cursor, {
    x: 5,
    y: 2,
    visible: false,
  });
  assert.equal(parseSnapshot(baseScreen).cursor, undefined, 'legacy snapshots do not invent a cursor');
  for (const [x, y] of [
    [95, 0],
    [0, 24],
    [-1, 0],
    [1.2, 0],
  ]) {
    assert.throws(() => parseSnapshot({ ...baseScreen, cursor: { x, y, visible: true } }), /invalid cursor/);
  }
});

test('working task time advances; completed task duration stays fixed regardless of idle time', () => {
  const task = { started_at: 1000, finished_at: null };
  assert.equal(taskTime(task, 31000), '30s');
  assert.equal(taskTime(task, 91000), '1m');
  const completed = { ...task, finished_at: 31000 };
  assert.equal(taskTime(completed, 91000), '30s');
  assert.equal(taskTime(completed, 86400000), '30s');
  assert.equal(taskTime(null, 91000), '');
  assert.equal(taskTime(task, 0), '0s');
});

test('task timing survives API and offline cache and leaves out reversed or malformed intervals', () => {
  const parsed = parseSessions({ sessions: [{ ...baseRow, task: { started_at: 1000, finished_at: 31000 } }] });
  assert.equal(taskTime(parsed.sessions[0]!.task, 100000), '30s');
  assert.deepEqual(parseSessions(JSON.parse(JSON.stringify(parsed))), parsed);
  assert.equal(parseSessions({ sessions: [baseRow] }).sessions[0]!.task, null);
  for (const task of [
    { started_at: 1000, finished_at: 999 },
    { started_at: '1000', finished_at: null },
    { started_at: -1, finished_at: null },
  ]) {
    assert.equal(parseSessions({ sessions: [{ ...baseRow, task }] }).sessions[0]!.task, null);
  }
});

test('assistant response survives API and cached sessions, with older peers remaining compatible', () => {
  const parsed = parseSessions({ sessions: [{ ...baseRow, latest_response: '마지막 응답 <b>원문</b>' }] });
  assert.equal(parsed.sessions[0]?.latestResponse, '마지막 응답 <b>원문</b>');
  assert.deepEqual(parseSessions(JSON.parse(JSON.stringify(parsed))), parsed);
  assert.equal(parseSessions({ sessions: [baseRow] }).sessions[0]?.latestResponse, '');
  assert.throws(() => parseSessions({ sessions: [{ ...baseRow, latest_response: 42 }] }));
});

test('latest request survives the API boundary and offline cache round trip', () => {
  const parsed = parseSessions({ sessions: [{ ...baseRow, latest_request: '최근 요청 <b>원문</b>' }] });
  assert.equal(parsed.sessions[0]?.latestRequest, '최근 요청 <b>원문</b>');
  assert.equal(parseSessions(parsed).sessions[0]?.latestRequest, '최근 요청 <b>원문</b>');
  assert.equal(parseSessions({ sessions: [baseRow] }).sessions[0]?.latestRequest, '');
  assert.throws(() => parseSessions({ sessions: [{ ...baseRow, latest_request: 42 }] }));
});

test('outstanding questions survive the API and offline cache without changing working state', () => {
  const parsed = parseSessions({ sessions: [{ ...baseRow, pending_questions: 2 }] });
  assert.equal(parsed.sessions[0]!.pendingQuestions, 2);
  assert.equal(parsed.sessions[0]!.state, 'working');
  assert.deepEqual(parseSessions(JSON.parse(JSON.stringify(parsed))), parsed);
  assert.equal(parseSessions({ sessions: [baseRow] }).sessions[0]!.pendingQuestions, 0);
  for (const pending_questions of [-1, 1.5, '1']) {
    assert.throws(() => parseSessions({ sessions: [{ ...baseRow, pending_questions }] }));
  }
});

test('reply envelopes and truncated cached envelopes never leak into the visible request preview', () => {
  const envelope =
    '<send_user_message_question_reply>' +
    JSON.stringify([{ answer: '실제 사용자 답변', questionItemId: '["request_user_input_async","call-one",0]' }]) +
    '</send_user_message_question_reply>';
  assert.equal(
    parseSessions({ sessions: [{ ...baseRow, latest_request: envelope }] }).sessions[0]!.latestRequest,
    '실제 사용자 답변',
  );
  assert.equal(
    parseSessions({ sessions: [{ ...baseRow, latestRequest: envelope.slice(0, 80) }] }).sessions[0]!.latestRequest,
    '',
  );
});

test('full daemon /api/sessions payload preserves every contract field across cache round-trip', () => {
  const daemonRow = {
    pane: '%9',
    target: 'work:1.2',
    tmux_session: 'work',
    window_index: '1',
    window_name: 'editor',
    pane_index: '2',
    position: { top: 10, left: 80 },
    agent: 'claude',
    cwd: '/repo',
    branch: 'main',
    state: 'working',
    state_at: 1_700_000_000_000,
    state_approx: false,
    unseen: false,
    task: { started_at: 1_700_000_000_000, finished_at: null },
    pending_questions: 1,
    latest_request: 'fix bug',
    latest_response: 'fixed',
    activity: 'Edit main.rs',
    name: 'engine',
    project: 'shop',
    name_duplicate: true,
    label_problem: null,
    unread: 2,
    waiting: true,
  };
  const parsed = parseSessions({ sessions: [daemonRow], held: [{ name: 'old', project: 'shop', count: 3 }] });
  assert.deepEqual(parsed.held, [{ project: 'shop', count: 3 }]);
  assert.equal(parsed.sessions[0]!.windowName, 'editor');
  assert.equal(parsed.sessions[0]!.tmuxSession, 'work');
  assert.equal(parsed.sessions[0]!.windowIndex, '1');
  assert.equal(parsed.sessions[0]!.paneIndex, '2');
  assert.deepEqual(parsed.sessions[0]!.position, { top: 10, left: 80 });
  assert.equal(parsed.sessions[0]!.activity, 'Edit main.rs');
  assert.deepEqual([parsed.sessions[0]!.name, parsed.sessions[0]!.project], ['engine', 'shop']);
  assert.equal(parsed.sessions[0]!.nameDuplicate, true);
  assert.deepEqual([parsed.sessions[0]!.unread, parsed.sessions[0]!.waiting], [2, true]);
  assert.deepEqual(parseSessions(JSON.parse(JSON.stringify(parsed))), parsed);
});

test('api forwards caller AbortSignal and preserves AbortError instead of reporting timeout', async () => {
  const prevFetch = globalThis.fetch;
  let forwarded: AbortSignal | undefined;
  globalThis.fetch = async (_input: string | URL | Request, init?: RequestInit) => {
    forwarded = init?.signal ?? undefined;
    return await new Promise<Response>((_resolve, reject) => {
      forwarded?.addEventListener('abort', () => {
        reject(new DOMException('Aborted', 'AbortError'));
      });
    });
  };
  try {
    const ctl = new AbortController();
    const pending = api('https://a.ts.net', '/api/file?meta=1', { signal: ctl.signal });
    ctl.abort();
    assert.equal(forwarded?.aborted, true);
    await assert.rejects(pending, (e: unknown) => e instanceof Error && e.name === 'AbortError');
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test('plainPreview keeps the words and drops Markdown marks', () => {
  assert.equal(plainPreview('**[Open map](https://m4.example/a?b=1)** is `ready`'), 'Open map is ready');
  assert.equal(plainPreview('See [the log](https://m4.exam'), 'See the log');
  assert.equal(plainPreview('## Done\nnext'), 'Done\nnext');
  assert.equal(plainPreview('rm *.ts in snake_case, 2 ** 3, a[0]'), 'rm *.ts in snake_case, 2 ** 3, a[0]');
});
