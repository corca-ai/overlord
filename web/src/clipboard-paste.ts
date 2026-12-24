// What a paste holds: text for the terminal, or an image. A terminal takes only text, so
// an image goes to the pane's host as a file, and its path is what gets pasted.
import { api, headers, record, text } from './protocol';

export type Clip = string | Blob;

const isImage = (type: string): boolean => type.startsWith('image/');
/** An original photo over a phone's connection takes longer than any other request. */
const UPLOAD_MS = 60_000;

/** The content of a paste event. Text wins, because office programs add a picture of it;
 *  a file copied in a file manager comes with its name as text, and there the file counts. */
export function pasted(data: DataTransfer | null): Clip {
  const value = data?.getData('text/plain') ?? '';
  const image = Array.from(data?.files ?? []).find((file) => isImage(file.type));
  return image && (!value || value === image.name) ? image : value;
}

async function held(items: ClipboardItem[], wanted: (type: string) => boolean): Promise<Blob | null> {
  for (const item of items) {
    const type = item.types.find(wanted);
    const blob = type ? await item.getType(type) : null;
    if (blob?.size) return blob;
  }
  return null;
}

/** The clipboard of this device, asked for once: Safari confirms each request with the reader. */
export async function readClipboard(): Promise<Clip> {
  const { clipboard } = navigator;
  if (typeof clipboard.read !== 'function') return clipboard.readText();
  const items = await clipboard.read();
  const words = await held(items, (type) => type === 'text/plain');
  if (words) return words.text();
  return (await held(items, isImage)) ?? '';
}

/** Leaves the image on the host of `url` and says where. */
export async function uploadImage(url: string, image: Blob): Promise<string> {
  const options = { method: 'POST', headers: { ...headers, 'content-type': image.type }, body: image };
  return text(record(await api(url, '/api/image', options, UPLOAD_MS))['path']);
}
