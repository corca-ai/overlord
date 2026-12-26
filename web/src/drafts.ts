// Edits not saved yet, by host and file. The panel that holds them gives way to another
// file, a diff or the list without asking; they are there again when the file is opened.

interface Draft {
  text: string;
  /** Of the file the edits were made to: if it changed since, saving asks first. */
  etag: string;
}
const drafts = new Map<string, Draft>();
const key = (url: string, path: string): string => `${url}|${path}`;

const warn = (e: Event): void => {
  e.preventDefault();
};
/** The browser asks before it leaves the page, but only while something would be lost. */
function guard(): void {
  if (drafts.size) window.addEventListener('beforeunload', warn);
  else window.removeEventListener('beforeunload', warn);
}

export const draftOf = (url: string, path: string): Draft | undefined => drafts.get(key(url, path));

export function keepDraft(url: string, path: string, draft: Draft): void {
  drafts.set(key(url, path), draft);
  guard();
}

/** With `text`, only if that is still what is kept: more may have been typed meanwhile. */
export function dropDraft(url: string, path: string, text?: string): void {
  if (text !== undefined && draftOf(url, path)?.text !== text) return;
  drafts.delete(key(url, path));
  guard();
}
