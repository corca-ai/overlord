import { missesMail, needsUser, type Session, type Task } from './protocol';
export const base = (p: string): string => p.split('/').filter(Boolean).at(-1) ?? p;
/** Agent prose for a one-line preview: Markdown marks and link addresses go, the words stay. The
 *  text is often cut short, so a link may lack its end. Lone `*` and `_` stay: globs and names. */
export function plainPreview(text: string): string {
  return text
    .replace(/!?\[([^\]]*)\]\([^)\s]*(?:\)|$|…)/g, '$1')
    .replace(/\*\*(?=\S)|(?<=\S)\*\*/g, '')
    .replace(/`+/g, '')
    .replace(/(^|\n)\s*#{1,6}\s+/g, '$1');
}
const compact = (s: number): string =>
  s < 60
    ? `${s}s`
    : s < 3600
      ? `${Math.floor(s / 60)}m`
      : s < 86400
        ? `${Math.floor(s / 3600)}h`
        : `${Math.floor(s / 86400)}d`;
export function taskTime(task: Task | null, now: number): string {
  if (!task) return '';
  const s = Math.max(0, Math.floor(((task.finished_at ?? now) - task.started_at) / 1000));
  return compact(s);
}
export function clock(ms: number): string {
  const d = new Date(ms),
    now = new Date();
  const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
  if (d.toDateString() === now.toDateString()) return time;
  const day = `${d.getMonth() + 1}/${d.getDate()}`;
  return `${d.getFullYear() === now.getFullYear() ? day : d.getFullYear() + '/' + day} ${time}`;
}
export const STORE = 'overlord:v1:';
export function mailNote(s: Session): string {
  const count = `${s.unread} unread message${s.unread === 1 ? '' : 's'}`;
  return missesMail(s) ? `${count}, but it is idle and does not wait for any` : count;
}
/** A session where only its icon is in sight, for those who cannot see that either. */
export function rowName(s: Session, live: boolean): string {
  const state = !live ? 'offline' : needsUser(s) ? 'needs you' : s.unseen ? 'new answer' : s.state;
  const mail = s.unread ? mailNote(s) : '';
  return [s.name, base(s.cwd), s.branch, s.agent, state, mail].filter(Boolean).join(', ');
}
/** Two lines that tell a session from its neighbours, and what more there is to say of each.
 *  Under a project that is who it is and on which machine; under a machine, where it works. */
export function rowPlace(s: Session, host: string, byProject: boolean): { main: string; sub: string; note: string } {
  const place = base(s.cwd);
  if (!byProject) return { main: place, sub: s.branch, note: '' };
  if (!s.name) return { main: place, sub: host, note: s.labelProblem };
  const note = s.nameDuplicate ? `Another pane on ${host} is called ${s.name} too` : s.labelProblem;
  return { main: `${s.name}@${host}`, sub: place, note };
}
export function requestLine(s: Session): string {
  return (
    plainPreview(s.latestRequest) ||
    (s.agent === 'shell' ? s.windowName : '') ||
    (s.state === 'needs_you' ? s.message || s.tool : '')
  );
}
export function agentLine(s: Session, live: boolean): { title: string; text: string } {
  if (live && needsUser(s)) {
    const prompt = s.activity || s.message || s.tool;
    if (prompt) return { title: prompt, text: `? ${prompt}` };
  }
  if (live && s.state === 'working' && s.activity) return { title: s.activity, text: `⋯ ${s.activity}` };
  if (s.latestResponse) return { title: s.latestResponse, text: `> ${plainPreview(s.latestResponse)}` };
  return { title: '', text: '' };
}
