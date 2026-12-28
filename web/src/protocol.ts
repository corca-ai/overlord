// Every network/storage boundary starts at unknown, never at an asserted API type.
export interface Snapshot {
  pane: string;
  text: string;
  width: number;
  height: number;
  mouse: boolean;
  mode: string;
  cursor?: Cell & { visible: boolean };
}
export interface Size {
  cols: number;
  rows: number;
}
export interface Cell {
  x: number;
  y: number;
}
type PointerAction = 'tap' | 'down' | 'move' | 'up' | 'wheel' | 'follow' | 'reset';
export interface Gesture extends Cell {
  action: PointerAction;
  delta: number;
  width: number;
  height: number;
}
export interface Peer {
  name: string;
  url: string;
}
export interface Task {
  started_at: number;
  finished_at: number | null;
}
export interface RecentLink {
  kind: 'file' | 'url';
  target: string;
  currentTurn?: boolean;
}
export interface Session {
  pane: string;
  target: string;
  tmuxSession: string;
  windowIndex: string;
  windowName: string;
  paneIndex: string;
  agent: string;
  cwd: string;
  branch: string;
  /** Its agent prints elsewhere than to the terminal. */
  headless: boolean;
  position: { top: number; left: number };
  task: Task | null;
  state: string;
  state_at: number;
  state_approx: boolean;
  pendingQuestions: number;
  recentLinks: RecentLink[];
  unseen: boolean;
  latestRequest: string;
  latestResponse: string;
  activity: string;
  tool: string;
  message: string;
  /** What its agent is called on its host, and the project it was put to. */
  name: string;
  project: string;
  /** Another pane of that host has the same name. */
  nameDuplicate: boolean;
  labelProblem: string;
  /** Messages of other agents it has not read, and whether it waits for some. */
  unread: number;
  waiting: boolean;
}
/** Messages kept for an agent that has ended, until its conversation goes on. */
export interface Held {
  project: string;
  count: number;
}
export interface Sessions {
  sessions: Session[];
  held: Held[];
}
export interface TailPeer {
  online: boolean | null;
  last_seen: string;
}
export type StreamStatus = '' | 'connecting' | 'live' | 'polling';
export function record(v: unknown): Record<string, unknown> {
  if (v === null || typeof v !== 'object' || Array.isArray(v)) throw new Error('invalid object');
  return v as Record<string, unknown>;
}
export function text(v: unknown): string {
  if (typeof v !== 'string') throw new Error('invalid string');
  return v;
}
export function number(v: unknown): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) throw new Error('invalid number');
  return v;
}
function optionalText(v: unknown): string {
  return v == null ? '' : text(v);
}
function requestPreview(value: unknown): string {
  const text = optionalText(value),
    open = '<send_user_message_question_reply>',
    close = '</send_user_message_question_reply>';
  if (!text.trim().startsWith(open)) return text;
  // Cached metadata and older peers can still contain a raw or truncated envelope.
  try {
    const body = text.trim().slice(open.length).split(close)[0]!;
    if (!text.includes(close)) return '';
    const answers = array(JSON.parse(body))
      .map((item) => optionalText(record(item)['answer']))
      .join(' · ')
      .replace(/\s+/gu, ' ')
      .trim();
    const chars = Array.from(answers);
    return chars.slice(0, 240).join('') + (chars.length > 240 ? '…' : '');
  } catch {
    return '';
  }
}
function array(v: unknown): unknown[] {
  if (!Array.isArray(v)) throw new Error('invalid array');
  return v;
}
export function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
function parseSnapshotSize(r: Record<string, unknown>): { width: number; height: number } {
  const width = number(r['width']),
    height = number(r['height']);
  if (
    !Number.isInteger(width) ||
    !Number.isInteger(height) ||
    width < 1 ||
    height < 1 ||
    width > 4096 ||
    width * height > 2_000_000
  )
    throw new Error('invalid screen size');
  return { width, height };
}
function parseSnapshotCursor(
  raw: unknown,
  width: number,
  height: number,
  mode: string,
): (Cell & { visible: boolean }) | undefined {
  if (raw == null) return undefined;
  const c = record(raw),
    x = number(c['x']),
    y = number(c['y']);
  if (!Number.isSafeInteger(x) || !Number.isSafeInteger(y) || x < 0 || y < 0 || x >= width || y >= height)
    throw new Error('invalid cursor');
  return { x, y, visible: c['visible'] === true && !mode };
}
export function parseSnapshot(v: unknown): Snapshot {
  const r = record(v);
  const { width, height } = parseSnapshotSize(r);
  const body = text(r['text']);
  if (body.length > 2_000_000) throw new Error('screen too large');
  const mode = optionalText(r['mode']);
  const snapshot: Snapshot = {
    pane: text(r['pane']),
    text: body,
    width,
    height,
    mouse: r['mouse'] === true,
    mode,
  };
  const cursor = parseSnapshotCursor(r['cursor'], width, height, mode);
  if (cursor) snapshot.cursor = cursor;
  return snapshot;
}
function field(r: Record<string, unknown>, snake: string, camel: string): unknown {
  return r[snake] ?? r[camel];
}
function parsePanePosition(raw: unknown, paneIndex: string): { top: number; left: number } {
  const rawPosition = raw == null ? null : record(raw);
  const position = rawPosition
    ? { top: number(rawPosition['top']), left: number(rawPosition['left']) }
    : { top: Number(paneIndex) || 0, left: 0 };
  if (
    !Number.isSafeInteger(position.top) ||
    !Number.isSafeInteger(position.left) ||
    position.top < 0 ||
    position.left < 0
  )
    throw new Error('invalid pane position');
  return position;
}
function parseSessionTask(raw: unknown): Task | null {
  if (raw == null) return null;
  const { started_at, finished_at = null } = record(raw);
  // An extension may tell nonsense. The session goes without a time then, not the host without its list.
  if (typeof started_at !== 'number' || !Number.isSafeInteger(started_at) || started_at < 0) return null;
  if (finished_at === null) return { started_at, finished_at };
  if (typeof finished_at !== 'number' || !Number.isSafeInteger(finished_at) || finished_at < started_at) return null;
  return { started_at, finished_at };
}
function parsePendingQuestions(r: Record<string, unknown>): number {
  const pendingQuestions = number(field(r, 'pending_questions', 'pendingQuestions') ?? 0);
  if (!Number.isSafeInteger(pendingQuestions) || pendingQuestions < 0)
    throw new Error('invalid pending question count');
  return pendingQuestions;
}
function parseRecentLink(item: unknown): RecentLink | null {
  if (!item || typeof item !== 'object') return null;
  const r = item as Record<string, unknown>;
  const kind = r['kind'];
  const target = r['target'];
  if ((kind !== 'file' && kind !== 'url') || typeof target !== 'string' || !target) return null;
  const currentTurn = field(r, 'current_turn', 'currentTurn') === true;
  return currentTurn ? { kind, target, currentTurn: true } : { kind, target };
}
function parseRecentLinks(raw: unknown): RecentLink[] {
  if (!Array.isArray(raw)) return [];
  const out: RecentLink[] = [];
  for (const item of raw) {
    const link = parseRecentLink(item);
    if (link) out.push(link);
  }
  return out;
}
function parseState(r: Record<string, unknown>): Pick<Session, 'state' | 'state_at' | 'state_approx' | 'unseen'> {
  return {
    state: text(r['state']),
    state_at: r['state_at'] == null ? 0 : number(r['state_at']),
    state_approx: r['state_approx'] === true,
    unseen: r['unseen'] === true,
  };
}
function parseLabel(
  r: Record<string, unknown>,
): Pick<Session, 'name' | 'project' | 'nameDuplicate' | 'labelProblem' | 'unread' | 'waiting'> {
  return {
    name: optionalText(r['name']),
    project: optionalText(r['project']),
    nameDuplicate: field(r, 'name_duplicate', 'nameDuplicate') === true,
    labelProblem: optionalText(field(r, 'label_problem', 'labelProblem')),
    unread: r['unread'] == null ? 0 : number(r['unread']),
    waiting: r['waiting'] === true,
  };
}
function parseSession(item: unknown): Session {
  const r = record(item);
  const target = text(r['target']);
  const paneIndex = optionalText(field(r, 'pane_index', 'paneIndex')) || (target.split('.').at(-1) ?? '');
  return {
    ...parseLabel(r),
    position: parsePanePosition(r['position'], paneIndex),
    task: parseSessionTask(r['task']),
    pendingQuestions: parsePendingQuestions(r),
    recentLinks: parseRecentLinks(field(r, 'recent_links', 'recentLinks')),
    pane: text(r['pane']),
    target,
    agent: text(r['agent']),
    cwd: text(r['cwd']),
    tmuxSession: optionalText(field(r, 'tmux_session', 'tmuxSession')) || target.replace(/:[^:]*$/, ''),
    windowIndex:
      optionalText(field(r, 'window_index', 'windowIndex')) || (target.split(':').at(-1)?.split('.')[0] ?? ''),
    windowName: optionalText(field(r, 'window_name', 'windowName')),
    paneIndex,
    branch: optionalText(r['branch']),
    headless: r['headless'] === true,
    ...parseState(r),
    latestRequest: requestPreview(field(r, 'latest_request', 'latestRequest')),
    latestResponse: optionalText(field(r, 'latest_response', 'latestResponse')),
    activity: optionalText(r['activity']),
    tool: optionalText(r['tool']),
    message: optionalText(r['message']),
  };
}
export function parseSessions(v: unknown): Sessions {
  const r = record(v);
  const held = array(r['held'] ?? []).map((item) => {
    const h = record(item);
    return { project: optionalText(h['project']), count: number(h['count']) };
  });
  return { sessions: array(r['sessions']).map(parseSession), held };
}
export function parsePeers(v: unknown): Peer[] {
  const r = record(v);
  const peers = array(r['peers']).map((p): Peer => {
    const r = record(p);
    return { name: text(r['name']), url: text(r['url']) };
  });
  return peers.length ? peers : [{ name: text(r['self']), url: '' }];
}
export function parseTailnet(v: unknown): Record<string, TailPeer> {
  return Object.fromEntries(
    Object.entries(record(record(v)['hosts'])).map(([name, item]) => {
      const r = record(item);
      return [
        name,
        { online: typeof r['online'] === 'boolean' ? r['online'] : null, last_seen: optionalText(r['last_seen']) },
      ];
    }),
  );
}
class ApiError extends Error {
  readonly status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}
/** The host does not know what was asked for. */
export const isMissing = (e: unknown): boolean => e instanceof ApiError && e.status === 404;
/** The host does not take what was sent, as one of another version may not. */
export const isInvalid = (e: unknown): boolean => e instanceof ApiError && e.status === 400;
export function isTransientError(e: unknown): boolean {
  if (e instanceof ApiError) return e.status === 408 || e.status === 429 || e.status >= 500;
  return true;
}
/** The host has forgotten the viewer that asked, which the screen notices a little later. */
export const isViewerLost = (e: unknown): boolean => e instanceof ApiError && e.status === 409;
/** It stopped for its user. */
/** Its messages lie there: it is idle, and nothing will make it look. */
export const missesMail = (s: Session): boolean => s.unread > 0 && s.state === 'idle' && !s.waiting;
export const needsUser = (s: Session): boolean => s.state === 'needs_you' || s.pendingQuestions > 0;
export async function responseJSON(r: Response): Promise<unknown> {
  if (r.ok) return (await r.json()) as unknown;
  // An error may not be ours (a proxy's HTML 502): report the status, not a JSON syntax error.
  let message = '';
  try {
    message = optionalText(record(await r.json())['error']);
  } catch {
    /* not a daemon error body */
  }
  throw new ApiError(r.status, message || `HTTP ${r.status}`);
}
export async function api(url: string, path: string, options: RequestInit = {}, limit = 6000): Promise<unknown> {
  const ctl = new AbortController();
  const caller = options.signal;
  let timedOut = false;
  const onCallerAbort = (): void => {
    ctl.abort();
  };
  if (caller?.aborted) ctl.abort();
  else caller?.addEventListener('abort', onCallerAbort, { once: true });
  const timer = setTimeout(() => {
    timedOut = true;
    ctl.abort();
  }, limit);
  try {
    return await responseJSON(await fetch(url + path, { ...options, signal: ctl.signal }));
  } catch (e) {
    if (e instanceof ApiError) throw e;
    if (timedOut) throw new Error('timeout');
    throw e instanceof Error && e.name === 'AbortError' ? e : new Error(errorMessage(e));
  } finally {
    clearTimeout(timer);
    caller?.removeEventListener('abort', onCallerAbort);
  }
}
export const headers = { 'content-type': 'application/json', 'x-overlord': '1' };
