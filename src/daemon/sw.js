// The dashboard's service worker: shows what Web Push brings, and leads a tap to its terminal.
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

const pages = () => self.clients.matchAll({ type: 'window', includeUncontrolled: true });

const showsFile = (page) => new URL(page.url).pathname.startsWith('/f/');

async function show(message) {
  const data = { title: 'Overlord', body: 'Agent update', url: '/', tag: 'overlord', ...message };
  // In sight is not looked at: the window may stand beside the one that is worked in. A tab that
  // shows only a file tells of no terminal.
  const watched = (await pages()).some((c) => c.visibilityState === 'visible' && c.focused && !showsFile(c));
  if (watched && data.tag !== 'overlord:test') return;
  await self.registration.showNotification(data.title, {
    body: data.body,
    icon: '/icon-180.png',
    badge: '/icon-180.png',
    tag: data.tag || 'overlord',
    renotify: true,
    data: { url: data.url || '/' },
  });
}

self.addEventListener('push', (e) => {
  let message = {};
  try {
    message = e.data?.json() ?? {};
  } catch {
    /* shown without its words */
  }
  e.waitUntil(show(message));
});

/** Whether the page went there by itself. Loading it again would cost what was typed in it. */
function asked(page, open) {
  return new Promise((resolve) => {
    const { port1, port2 } = new MessageChannel();
    const timer = setTimeout(() => resolve(false), 1500);
    port1.onmessage = () => {
      clearTimeout(timer);
      port1.close();
      resolve(true);
    };
    page.postMessage({ open }, [port2]);
  });
}

async function lead(target) {
  // A tab that shows only a file is left alone.
  const page = (await pages()).find((c) => !showsFile(c));
  if (!page) return self.clients.openWindow(target);
  const focused = await page.focus();
  if (await asked(focused, target)) return focused;
  return focused.navigate(target).catch(() => focused);
}

self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  e.waitUntil(lead(e.notification.data?.url || '/'));
});
