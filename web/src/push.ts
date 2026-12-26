// Browser Web Push subscription lifecycle for Overlord's Service Worker (/sw.js).
import { api, headers, record } from './protocol';

export type PushState = 'unsupported' | 'denied' | 'subscribed' | 'unsubscribed';

function pushSupported(): boolean {
  return (
    typeof window !== 'undefined' && 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window
  );
}

function base64UrlToBytes(input: string): Uint8Array<ArrayBuffer> {
  const padded = input + '='.repeat((4 - (input.length % 4)) % 4);
  const raw = atob(padded.replace(/-/g, '+').replace(/_/g, '/'));
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

function bytesToBase64Url(buf: ArrayBuffer | null): string {
  if (!buf) return '';
  let bin = '';
  for (const b of new Uint8Array(buf)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

async function existingSubscription(): Promise<PushSubscription | null> {
  const reg = await navigator.serviceWorker.getRegistration('/sw.js');
  if (!reg) return null;
  return reg.pushManager.getSubscription();
}

export async function getPushState(): Promise<PushState> {
  if (!pushSupported()) return 'unsupported';
  if (Notification.permission === 'denied') return 'denied';
  try {
    const reg = await navigator.serviceWorker.getRegistration('/sw.js');
    if (reg) void reg.update().catch(() => undefined);
    const sub = reg ? await reg.pushManager.getSubscription() : null;
    return sub ? 'subscribed' : 'unsubscribed';
  } catch {
    return 'unsubscribed';
  }
}

async function ensureSubscription(reg: ServiceWorkerRegistration, publicKey: string): Promise<PushSubscription> {
  let sub = await reg.pushManager.getSubscription();
  if (sub && bytesToBase64Url(sub.options.applicationServerKey) !== publicKey) {
    await sub.unsubscribe().catch(() => undefined);
    sub = null;
  }
  return (
    sub ??
    reg.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: base64UrlToBytes(publicKey),
    })
  );
}

export async function enablePush(): Promise<PushState> {
  if (!pushSupported()) return 'unsupported';
  const perm = await Notification.requestPermission();
  if (perm !== 'granted') return perm === 'denied' ? 'denied' : 'unsubscribed';
  await navigator.serviceWorker.register('/sw.js', { scope: '/' });
  await subscribe(await navigator.serviceWorker.ready);
  void api('', '/api/push/test', { method: 'POST', headers, body: '{}' }).catch(() => undefined);
  return 'subscribed';
}

/** Tells the host of this browser again. It forgets one that could not be reached, or the oldest of many. */
export async function renewPush(): Promise<void> {
  if (!pushSupported() || Notification.permission !== 'granted') return;
  try {
    const reg = await navigator.serviceWorker.getRegistration('/sw.js');
    if (reg && (await reg.pushManager.getSubscription())) await subscribe(reg);
  } catch {
    /* Asked again with the next page. */
  }
}

async function subscribe(reg: ServiceWorkerRegistration): Promise<void> {
  const vapid = record(await api('', '/api/push/vapid'));
  const publicKey = typeof vapid['publicKey'] === 'string' ? vapid['publicKey'] : '';
  if (!publicKey) throw new Error('VAPID public key unavailable');
  const sub = await ensureSubscription(reg, publicKey);
  const p256dh = bytesToBase64Url(sub.getKey('p256dh'));
  const auth = bytesToBase64Url(sub.getKey('auth'));
  await api('', '/api/push/subscribe', {
    method: 'POST',
    headers,
    body: JSON.stringify({ endpoint: sub.endpoint, p256dh, auth }),
  });
}

export async function disablePush(): Promise<PushState> {
  if (!pushSupported()) return 'unsupported';
  const sub = await existingSubscription();
  if (sub) {
    await api('', '/api/push/unsubscribe', {
      method: 'POST',
      headers,
      body: JSON.stringify({ endpoint: sub.endpoint }),
    }).catch(() => undefined);
    await sub.unsubscribe().catch(() => undefined);
  }
  return 'unsubscribed';
}

/** A tap on a notification: `open` goes to its terminal, and says if this page could. */
export function onNotificationTap(open: (path: string) => boolean, signal: AbortSignal): void {
  if (!('serviceWorker' in navigator)) return;
  navigator.serviceWorker.addEventListener(
    'message',
    (e: MessageEvent<{ open?: unknown } | null>) => {
      const path = e.data?.open;
      if (typeof path === 'string' && open(path)) e.ports[0]?.postMessage(true);
    },
    { signal },
  );
}
