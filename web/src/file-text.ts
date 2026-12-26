// What an editor holds is text with plain line feeds; a file is bytes. This keeps what the
// text leaves out, so that saving a file changes only what was edited.

export interface TextFormat {
  bom: boolean;
  crlf: boolean;
}
export interface FileText {
  /** As the editor holds it. */
  text: string;
  format: TextFormat;
  /** Why the text cannot be turned back into the same bytes; '' when it can. */
  locked: string;
}

const PLAIN: TextFormat = { bom: false, crlf: false };

export function decodeFile(bytes: ArrayBuffer): FileText {
  let text: string;
  try {
    text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return { text: new TextDecoder().decode(bytes), format: PLAIN, locked: 'not UTF-8, read-only' };
  }
  const bom = text.startsWith('\uFEFF');
  if (bom) text = text.slice(1);
  if (!text.includes('\r')) return { text, format: { bom, crlf: false }, locked: '' };
  const unified = text.replaceAll('\r\n', '\n');
  const same = unified.replaceAll('\n', '\r\n') === text && !unified.includes('\r');
  if (!same) return { text, format: PLAIN, locked: 'mixed line endings, read-only' };
  return { text: unified, format: { bom, crlf: true }, locked: '' };
}

export const encodeFile = (text: string, format: TextFormat = PLAIN): string =>
  (format.bom ? '\uFEFF' : '') + (format.crlf ? text.replaceAll('\n', '\r\n') : text);
