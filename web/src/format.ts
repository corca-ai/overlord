import { needsUser, type Session, type Task } from './protocol';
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
/** A session where only its icon is in sight, for those who cannot see that either. */
export function rowName(s: Session, live: boolean): string {
  const state = !live ? 'offline' : needsUser(s) ? 'needs you' : s.unseen ? 'new answer' : s.state;
  return [base(s.cwd), s.branch, s.agent, state].filter(Boolean).join(', ');
}
