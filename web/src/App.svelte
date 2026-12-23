<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Detail, { type VkbHandler } from './Detail.svelte';
  import type VirtualKeyboard from './VirtualKeyboard.svelte';
  import PaneTree from './PaneTree.svelte';
  import CreateTerminal from './CreateTerminal.svelte';
  import SettingsModal from './SettingsModal.svelte';
  import { chooseTerminal, chooseTheme, loadTerminalChoice, loadThemeChoice } from './theme';
  import VoiceComposer from './VoiceComposer.svelte';
  import { treeOrder, loopNeighbor, selectionDirection } from './tree-order';
  import { filePagePath, parseDrawerQuery, parseFilePage, parseFileQuery, parseRoute, syncHistory, terminalPath, type DrawerRoute, type FileRoute } from './route';
  import FilePage from './FilePage.svelte';
  import { mergeVisiblePages, touchWarmPanes } from './warm-panes';
  import { attachSplitHandle, clampSideWidth, DEFAULT_SIDE_WIDTH, loadSideWidth, RAIL_SIDE_WIDTH, saveSideWidth, sidebarMode } from './split-pane';
  import { activeTypography, loadLocalSettings, pushSettingsToHosts, saveLocalSettings, syncSettingsAcrossHosts, type AppSettings } from './settings';
  import { releaseStickyViewports } from './live-screen';
  import { cubeEase } from './swipe-motion';
  import { attachQuotaAlignment, attachViewportFit } from './viewport';
  import { watchFields, type FieldTyping } from './field-typing';
  import { hasOpenModal, isCoarsePointer, prefersReducedMotion } from './dom-guards';
  import MachineStats from './MachineStats.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import { parseQuotas, codexAccountNumbers, nextQuotaPollAt, quotaRows, type Quotas } from './quotas';
  import { merge, parseMetrics, type Metrics } from './metrics';
  import { api, errorMessage, parseSessions, parseTailnet, record, headers, type Peer, type Session, type Sessions, type TailPeer } from './protocol';
  import { updateFavicon } from './favicon';
  import { backoffMs, countUnreadSessions, createHost, fetchHostSessions, hasActiveSessions, hasShortRunningTask, hostConnectionNotice, isHostFailed, isHostOnline, loadCachedQuotas, loadInitialPeers, metricsPollInterval, saveCachedQuotas, saveCachedSessions, sessionPollInterval, sortSessionRows, type Host } from './host-state';
  interface Selection { host: Host; pane: string }
  const lastOkAt = new Map<string, number>();
  let hosts = $state<Host[]>([]), selected = $state<Selection | null>(null), hostData = $state.raw<Record<string, Sessions | null>>({}), hostMetrics = $state.raw<Record<string, Metrics | null>>({});
  let tailnet = $state<Record<string, TailPeer>>({}), tailnetAt = 0;
  let now = $state(Date.now()), wide = $state(false), focused = $state(document.hasFocus());
  const metricsNow = $derived(Math.floor(now / 5000) * 5000);
  const quotaNow = $derived(Math.floor(now / 30_000) * 30_000);
  let stopped = false;
  let filePage = $state.raw<{ url: string; name: string; file: FileRoute } | null>(null), routeFile = $state<FileRoute | null>(null), routeDrawer = $state<DrawerRoute | null>(null); const paneFiles = new Map<string, FileRoute>(), savedFile = (h: string, p: string): FileRoute | null => paneFiles.get(h + '|' + p) ?? null;
  let settings = $state<AppSettings>(loadLocalSettings()), settingsOpen = $state(false), syncNote = $state('');
  let voiceOpen = $state(false), voiceRef = $state<VoiceComposer>(), voiceLastSent = $state<Record<string, string>>({});
  const hostSummaries = $derived(hosts.map((h) => ({ name: h.name, url: h.url, online: isHostOnline(h) })));
  function sendVoice(value: string): void {
    voiceOpen = false;
    if (selected) voiceLastSent = { ...voiceLastSent, [selected.host.name + '|' + selected.pane]: value };
    activeVkb()?.text(value, false);
    activeVkb()?.key('Enter');
  }
  const mobileRailActive = $derived(!wide && settings.mobileRail && selected !== null);
  const listVisible = $derived(wide || mobileRailActive || selected === null);
  let sideWidth = $state<number | null>(loadSideWidth());
  let viewportWidth = $state(window.innerWidth);
  const sideMode = $derived(mobileRailActive ? 'rail' : sidebarMode(sideWidth, wide));
  const statsVisible = $derived(listVisible && sideMode !== 'rail');
  const typo = $derived(activeTypography(settings, wide));
  $effect(() => {
    const s = document.documentElement.style;
    s.setProperty('--ui-scale', String(typo.uiScale));
    s.setProperty('--editor-font-size', `${typo.editorFontSize}px`);
    s.setProperty('--editor-line-height', String(typo.editorLineHeight));
  });
  $effect(() => {
    const s = document.documentElement.style;
    if (wide && sideWidth !== null) s.setProperty('--side-w', `${clampSideWidth(sideWidth, viewportWidth)}px`); else s.removeProperty('--side-w');
    if (statsVisible && !document.hidden) hosts.forEach((h) => { if (!h.metricsTimer && !h.metricsBusy) void pollMetrics(h); });
  });
  const bindSplit = (node: HTMLElement): { destroy: () => void } => attachSplitHandle(node, (w) => { sideWidth = w; });
  function stepSplit(delta: number): void {
    const cur = sideWidth ?? DEFAULT_SIDE_WIDTH;
    const next = clampSideWidth(cur <= RAIL_SIDE_WIDTH && delta > 0 ? 110 : cur + delta, window.innerWidth);
    sideWidth = next;
    saveSideWidth(next);
  }
  let quotas = $state<Record<string, Quotas>>({});
  // The quota summary's 5h, 7d and month columns stand exactly above the CPU, GPU and
  // MEM columns of the machines below. Those belong to the tree's own grid, whose
  // tracks depend on its content, so their place is measured rather than repeated.
  let listpane = $state<HTMLDivElement>(), listEl = $state<HTMLDivElement>(), quotaColumns = $state('');
  let listFromBottom: number | null = null;
  $effect.pre(() => { void sideMode; if (listEl) listFromBottom = listEl.scrollHeight - listEl.clientHeight - listEl.scrollTop; });
  $effect(() => {
    void sideMode;
    if (listEl && listFromBottom !== null) {
      listEl.scrollTop = Math.max(0, listEl.scrollHeight - listEl.clientHeight - listFromBottom);
      listFromBottom = null;
    }
  });
  let quotaAligner: { align: () => void; destroy: () => void } | undefined;
  $effect(() => {
    if (!listpane) return;
    quotaAligner = attachQuotaAlignment(listpane, () => listVisible, (cols) => { quotaColumns = cols; });
    return () => { quotaAligner?.destroy(); quotaAligner = undefined; };
  });
  $effect(() => { void hosts.length; void wide; void Object.values(quotas); void typo.uiScale; if (listVisible) quotaAligner?.align(); });
  const codexAccounts = $derived(codexAccountNumbers(quotas, quotaNow));
  const quotaNextAt = new Map<string, number>();
  let quotaBusy = false, quotaPublished = '', quotaTimer: ReturnType<typeof setTimeout> | undefined;
  function stopQuotaTimer(): void { clearTimeout(quotaTimer); quotaTimer = undefined; }
  function scheduleQuotas(): void {
    stopQuotaTimer();
    if (stopped || document.hidden || !listVisible || !hosts.length) return;
    const nextAt = Math.min(...hosts.map((h) => quotaNextAt.get(h.name) ?? 0));
    quotaTimer = setTimeout(() => { quotaTimer = undefined; void pollQuotas(); }, Math.max(1000, nextAt - Date.now()));
  }
  async function publishQuotaCache(): Promise<void> {
    const accounts = quotaRows(Object.values(quotas), Date.now()).flatMap((row) => (row.account ? [row.account] : []));
    if (!accounts.length) return;
    const body = JSON.stringify({ accounts });
    if (body === quotaPublished) return;
    try { await api('', '/api/quota-cache', { method: 'POST', headers, body }); quotaPublished = body; }
    catch { /* Older/offline hosts keep the browser copy. */ }
  }
  async function pollQuotas(): Promise<void> {
    stopQuotaTimer();
    if (stopped || document.hidden || !listVisible || quotaBusy) return;
    const due = hosts.filter((h) => Date.now() >= (quotaNextAt.get(h.name) ?? 0));
    if (!due.length) { scheduleQuotas(); return; }
    quotaBusy = true;
    try {
      await Promise.allSettled(due.map(async (h) => {
        quotaNextAt.set(h.name, Date.now() + 600000);
        try {
          const data = parseQuotas(await api(h.url, '/api/quotas'));
          if (stopped) return;
          quotas[h.name] = data;
          quotaNextAt.set(h.name, nextQuotaPollAt(data, Date.now()));
          saveCachedQuotas(h.name, data);
        } catch { quotaNextAt.set(h.name, Date.now() + 15000); }
      }));
      await publishQuotaCache();
    } finally { quotaBusy = false; scheduleQuotas(); }
  }
  const rows = $derived(sortSessionRows(hosts.flatMap((h) => (hostData[h.name]?.sessions ?? []).map((s) => ({ h, s, live: isHostOnline(h) })))));
  const hasShortTask = $derived(listVisible && hasShortRunningTask(rows, now));
  let clockTimer: ReturnType<typeof setTimeout> | undefined;
  function stopClock(): void { clearTimeout(clockTimer); clockTimer = undefined; }
  function scheduleClock(): void {
    stopClock();
    if (stopped || document.hidden || !listVisible) return;
    clockTimer = setTimeout(() => {
      clockTimer = undefined;
      if (stopped || document.hidden || !listVisible) return;
      now = Date.now();
      scheduleClock();
    }, hasShortTask ? 1000 : 15_000);
  }
  $effect(() => { void hasShortTask; void listVisible; scheduleClock(); return stopClock; });
  const knownHosts = $derived(new Set(hosts.filter((h) => hostData[h.name] != null).map((h) => h.name))), onlineHosts = $derived(new Set(hosts.filter(isHostOnline).map((h) => h.name)));
  const navigation = $derived(treeOrder(rows, hosts));
  const navigationIndex = $derived(navigation.findIndex((row) => row.h.name === selected?.host.name && row.s.pane === selected?.pane));
  let entryDirection = $state<-1 | 0 | 1>(0), warmPanes = $state<Selection[]>([]);
  let swipe = $state<{ target: Selection; direction: -1 | 1; offset: number; width: number; dragging: boolean; committed: boolean } | null>(null);
  let turn = $state<{from:Selection;target:Selection;direction:-1|1;width:number;offset:number;complete:boolean;ready:boolean}|null>(null);
  let turnFrame=0,turnVersion=0,deck=$state<HTMLDivElement>();
  function cancelTurn():void {cancelAnimationFrame(turnFrame);turnFrame=0;turnVersion++;turn=null;}
  const same = (a: Selection | null, b: Selection | null): boolean => !!a && !!b && a.host.name === b.host.name && a.pane === b.pane;
  const visiblePages = $derived(turn ? [turn.from, turn.target] : selected ? [selected, ...(swipe && !same(selected, swipe.target) ? [swipe.target] : [])] : []);
  const pages = $derived(selected ? mergeVisiblePages(visiblePages, warmPanes) : []);
  function previewSwipe(from: Selection, offset: number, width: number, dragging: boolean): void {
    if (!same(from, selected)) return;
    if (!dragging || !offset) { swipe = null; return; }
    const direction = offset < 0 ? 1 : -1;
    const next = loopNeighbor(navigation,navigationIndex,direction);
    if (!next || navigationIndex < 0) { swipe = null; return; }
    swipe = { target: {host: next.h, pane: next.s.pane}, direction, offset, width, dragging:true, committed:false };
  }
  function arrived(target: Selection): void {
    if(turn&&same(turn.target,target)){if(turn.complete)cancelTurn();else turn={...turn,ready:true};}
    if (swipe?.committed && same(swipe.target, target)) swipe = null;
  }
  const unread = $derived(countUnreadSessions(hosts.map((h) => ({ online: isHostOnline(h), sessions: hostData[h.name]?.sessions }))));
  $effect(() => { updateFavicon(unread); });
  const setHostData = (name: string, data: Sessions): void => { hostData = { ...hostData, [name]: data }; };
  async function refreshHostSessions(host: Host): Promise<void> {
    try { host.lastRaw = ''; host.etag = ''; setHostData(host.name, parseSessions(await api(host.url, '/api/sessions'))); }
    catch { void poll(host); }
  }
  function markHostOk(h: Host): number { const okAt = Date.now(); lastOkAt.set(h.name, okAt); if (!h.connected) h.connected = true; if (h.fails !== 0) h.fails = 0; if (h.error !== null) h.error = null; return okAt; }
  function applyPollData(h: Host, data: Sessions): void {
    const raw = JSON.stringify(data), changed = raw !== h.lastRaw || h.error !== null || !h.connected, okAt = markHostOk(h);
    if (changed) {
      h.lastRaw = raw; h.savedAt = okAt; now = okAt;
      setHostData(h.name, data);
      saveCachedSessions(h.name, data, okAt);
    }
    if (selected?.host.name !== h.name || document.hidden || (!touch && !focused)) return;
    const openSession = data.sessions.find((s) => s.pane === selected?.pane);
    if (openSession?.unseen) markSeen(h, openSession.pane);
  }
  const pollInterval = (h: Host): number => h.error ? backoffMs(h.fails) : sessionPollInterval({ listVisible, focused, hasActive: selected?.host.name === h.name, anyBusy: hasActiveSessions(hostData[h.name]?.sessions) });
  function applyPollResult(h: Host, res: { data: Sessions | null; etag: string }): void { h.etag = res.etag; if (res.data) applyPollData(h, res.data); else markHostOk(h); }
  async function poll(h: Host): Promise<void> {
    clearTimeout(h.timer); h.timer = undefined;
    if (stopped || document.hidden || h.polling) return;
    h.polling = true;
    const revision = h.mutation;
    try {
      const active = touch || navigator.maxTouchPoints > 0 || document.hasFocus();
      const res = await fetchHostSessions(h.url, h.connected ? h.etag : '', active);
      if (!stopped && revision === h.mutation) applyPollResult(h, res);
    } catch (e) { if (!stopped && revision === h.mutation) { h.fails++; h.error = errorMessage(e); } }
    finally { h.polling = false; }
    void lookupTailnet();
    if (!stopped && !document.hidden) h.timer = setTimeout(() => { void poll(h); }, pollInterval(h));
  }
  // Load history: one full hour on first contact, then only new 5 s samples.
  // Paused while hidden or while a phone shows a terminal over the list.
  async function pollMetrics(h: Host): Promise<void> {
    clearTimeout(h.metricsTimer); h.metricsTimer = undefined;
    if (stopped || document.hidden || h.metricsBusy || !statsVisible) return;
    h.metricsBusy = true;
    try {
      const next = parseMetrics(await api(h.url, `/api/metrics?since=${hostMetrics[h.name]?.samples.at(-1)?.seq ?? 0}`));
      if (!stopped) hostMetrics = { ...hostMetrics, [h.name]: merge(hostMetrics[h.name] ?? null, next) };
    } catch { /* host status is reported by session polling */ }
    finally { h.metricsBusy = false; }
    if (!stopped && !document.hidden && statsVisible) h.metricsTimer = setTimeout(() => { void pollMetrics(h); }, h.error ? backoffMs(h.fails) : metricsPollInterval(focused));
  }
  async function lookupTailnet(): Promise<void> {
    if (stopped || Date.now() - tailnetAt < 15000 || !hosts.some((h) => h.error)) return;
    for (const h of hosts.filter(isHostOnline)) {
      try { tailnetAt = Date.now(); const value = parseTailnet(await api(h.url, '/api/tailnet')); if (!stopped) tailnet = value; return; }
      catch { tailnetAt = 0; }
    }
  }
  const connectionNotice = (h: Host): string => hostConnectionNotice(h, tailnet[h.name], lastOkAt.get(h.name));
  let moving = $state(false), moveError = $state(''), moveErrorTimer: ReturnType<typeof setTimeout> | undefined;
  let creation = $state<{ host: Host; kind: 'window' | 'pane'; basis: Session | null } | null>(null);
  function requestCreate(peer: Peer, kind: 'window' | 'pane', basis: Session | null): void {
    const host = hosts.find(h => h.name === peer.name);
    if (host && isHostOnline(host) && !moving) creation = { host, kind, basis };
  }
  async function createTerminal(options: { request_id: string; kind: 'window' | 'pane'; target: string | null; cwd: string }): Promise<void> {
    const dialog = creation; if (!dialog) return;
    const host = dialog.host;
    if (selected?.host.name === host.name) select(null);
    host.mutation++;
    const result = record(await api(host.url, '/api/terminal-create', { method: 'POST', headers, body: JSON.stringify(options) }));
    const pane = result['pane'];
    if (typeof pane !== 'string' || !/^%\d+$/.test(pane)) throw Error('Invalid new pane');
    host.mutation++;
    // Creation has succeeded even if the follow-up metadata fetch is lost.
    await refreshHostSessions(host);
    creation = null;
    open(host, pane);
  }
  async function movePane(peer: Peer, source: string, target: string, mode: 'swap' | 'join' | 'before' | 'after' | 'new-window' | 'window-before' | 'window-after'): Promise<boolean> {
    const host = hosts.find((h) => h.name === peer.name);
    if (!host || !isHostOnline(host) || moving) return false;
    moving = true; moveError = ''; host.mutation++;
    try {
      try {
        await api(host.url, '/api/pane-move', { method: 'POST', headers, body: JSON.stringify({ source, target, mode }) });
      } catch (e) {
        // The notice covers the quota rows; nothing else would ever dismiss it.
        moveError = errorMessage(e); clearTimeout(moveErrorTimer);
        moveErrorTimer = setTimeout(() => { moveError = ''; }, 6000);
        return false;
      }
      host.mutation++;
      // The panes have moved. A failed refresh must not report a rejection:
      // repeating a swap would undo it. The regular poll catches up instead.
      await refreshHostSessions(host);
      return true;
    } finally { moving = false; }
  }
  const detailClosers = new Map<string, (keepSize?: boolean) => void>();
  function registerClose(key: string, close: (keepSize?: boolean) => void): () => void {
    detailClosers.set(key, close);
    return () => { if (detailClosers.get(key) === close) detailClosers.delete(key); };
  }
  const releaseAllSticky = (): void => { for (const h of hosts) if (isHostOnline(h)) releaseStickyViewports(h.url); };
  const touch = isCoarsePointer();
  let vkbOpen = $state(true), vkbControl = $state(false);
  // A field of the page that has focus: the keyboard is there for it on every screen, and types into it.
  let field = $state.raw<FieldTyping | null>(null);
  let vkb = $state<VirtualKeyboard | undefined>(undefined);
  type VkbCtor = typeof VirtualKeyboard;
  let VkbComponent = $state.raw<VkbCtor | null>(null);
  const vkbVisible = $derived(touch && (field !== null || (vkbOpen && selected !== null)));
  $effect(() => {
    if (vkbVisible && !VkbComponent) {
      void import('./VirtualKeyboard.svelte')
        .then((m) => { if (!stopped) VkbComponent = m.default; })
        .catch(() => { /* allow retry on next focus */ });
    }
  });
  const vkbHandlers = new Map<string, VkbHandler>();
  function registerVkb(key: string, handler: VkbHandler): () => void {
    vkbHandlers.set(key, handler);
    return () => { if (vkbHandlers.get(key) === handler) vkbHandlers.delete(key); };
  }
  const activeVkb = (): VkbHandler | undefined => (selected ? vkbHandlers.get(selected.host.url + '|' + selected.pane) : undefined);
  const flushVkb = (): void => { vkb?.flush(); };
  const vkbTarget = (): FieldTyping | VoiceComposer | VkbHandler | undefined => field ?? (voiceOpen && voiceRef ? voiceRef : activeVkb());
  const releaseControl = (): void => { if (field) vkbControl = false; };
  $effect(() => touch ? watchFields({ flush: flushVkb, change: (next) => { field = next; vkbControl = false; } }) : undefined);
  $effect(() => { if (field && VkbComponent) void tick().then(() => { field?.reveal(); }); });
  function markSeen(host: Host, pane: string): void {
    const target = hostData[host.name]?.sessions.find((s) => s.pane === pane);
    if (target && target.unseen) {
      host.mutation++;
      // An optimistic read changes the local list even if /api/seen fails.
      host.lastRaw = ''; host.etag = '';
      setHostData(host.name, { sessions: hostData[host.name]!.sessions.map((s) => (s.pane === pane ? { ...s, unseen: false } : s)) });
    }
    if (!isHostOnline(host)) return;
    void api(host.url, '/api/seen', { method: 'POST', headers, body: JSON.stringify({ pane }) }).catch(() => { /* best-effort */ });
  }
  function select(next: Selection | null, direction: -1 | 0 | 1 = 0): void {
    if (selected?.host.url === next?.host.url && selected?.pane === next?.pane) return;
    vkb?.flush();
    vkbControl = false;
    cancelTurn();
    const switching = next !== null;
    if (selected) detailClosers.get(selected.host.url + '|' + selected.pane)?.(switching);
    if (!switching) releaseAllSticky();
    if (!direction || (swipe && !same(swipe.target, next))) swipe = null;
    entryDirection = direction; selected = next;
    if (next) { warmPanes = touchWarmPanes(warmPanes, next); markSeen(next.host, next.pane); }
    else if (!document.hidden) {
      now = Date.now();
      hosts.forEach((h) => { void poll(h); void pollMetrics(h); });
      void pollQuotas();
    }
  }
  function updateFileUrl(target: { host: Host; pane: string }, file: FileRoute | null, replace = false): void {
    if (!same(target, selected)) return;
    // A file opened from the file browser remembers the listing it came from, so that closing it returns there.
    const key = target.host.name + '|' + target.pane, held = record(history.state ?? {})['drawer'], from = routeDrawer ? location.search : typeof held === 'string' ? held : '';
    if (file) { paneFiles.set(key, file); routeDrawer = null; } else { paneFiles.delete(key); routeDrawer = parseDrawerQuery(from); }
    routeFile = file;
    syncHistory(terminalPath(target.host.name, target.pane, file, file ? null : routeDrawer), { detail: true, host: target.host.name, pane: target.pane, ...(file && from ? { drawer: from } : {}) }, replace);
  }
  function updateDrawerUrl(target: { host: Host; pane: string }, drawer: DrawerRoute | null, replace = false): void {
    if (!same(target, selected)) return;
    if (drawer) { routeFile = null; paneFiles.delete(target.host.name + '|' + target.pane); }
    routeDrawer = drawer;
    syncHistory(terminalPath(target.host.name, target.pane, null, drawer), { detail: true, host: target.host.name, pane: target.pane }, replace);
  }
  function open(h: Host, pane: string): void {
    const target = { host: h, pane }, from = selected;
    if (!same(from, target)) { routeDrawer = null; routeFile = savedFile(h.name, pane); }
    const targetIndex = navigation.findIndex((row) => row.h.name === h.name && row.s.pane === pane);
    const direction = selectionDirection(navigationIndex, targetIndex);
    const animate = (wide || mobileRailActive) && from && direction !== 0 && !prefersReducedMotion();
    const width = deck?.clientWidth ?? 0;
    select(target, animate ? direction : 0);
    if (animate && width > 0) {
      turn = { from, target, direction, width, offset: 0, complete: false, ready: false };
      const version = turnVersion;
      let start: number | null = null;
      void tick().then(() => {
        if (version !== turnVersion || !turn) return;
        const step = (time: number): void => {
          if (version !== turnVersion || !turn) return;
          start ??= time;
          const progress = Math.min(1, (time - start) / 220);
          turn = { ...turn, offset: -direction * width * cubeEase(progress), complete: progress === 1 };
          if (progress < 1) turnFrame = requestAnimationFrame(step);
          else if (turn.ready) cancelTurn();
        };
        turnFrame = requestAnimationFrame(step);
      });
    }
    syncHistory(terminalPath(h.name, pane, routeFile, routeDrawer), { detail: true, host: h.name, pane });
  }
  function navigate(direction: -1 | 1): void {
    const index = navigation.findIndex((row) => row.h.name === selected?.host.name && row.s.pane === selected?.pane);
    const row = loopNeighbor(navigation,index,direction);
    if (row) {
      const next = {host:row.h,pane:row.s.pane};
      routeDrawer = null; routeFile = savedFile(next.host.name, next.pane);
      if (swipe && same(swipe.target,next)) swipe = {...swipe, committed:true, dragging:false};
      select(next,direction);
      syncHistory(terminalPath(next.host.name, next.pane, routeFile), { detail: true, host: next.host.name, pane: next.pane });
    }
  }
  function back(): void {
    routeFile = null; routeDrawer = null;
    const goList = (): void => { select(null); syncHistory('/', { list: true }, true); };
    if (record(history.state ?? {})['detail'] !== true) { goList(); return; }
    history.back();
    setTimeout(() => { if (!stopped && (selected !== null || location.pathname !== '/')) goList(); }, 80);
  }

  function initHost(p: Peer): Host {
    const { host: h, data } = createHost(p);
    if (data) setHostData(h.name, data);
    const cached = loadCachedQuotas(h.name);
    if (cached) quotas[h.name] = cached;
    return h;
  }

  let settingsPushSeq = 0;
  function updateSettings(next: AppSettings): void {
    settings = next;
    saveLocalSettings(next);
    const urls = hosts.map((h) => h.url);
    if (!urls.length) return;
    const seq = ++settingsPushSeq;
    syncNote = 'Syncing…';
    void pushSettingsToHosts(urls, next).then((ok) => {
      if (seq === settingsPushSeq) syncNote = `Synced to ${ok}/${urls.length} hosts`;
    });
  }
  /** `/f/<host>?file=…`: a file of a known host, on a page that belongs to no terminal. */
  function routedFilePage(): { url: string; name: string; file: FileRoute } | null {
    const name = parseFilePage(location.pathname), host = name === null ? undefined : hosts.find((h) => h.name === name);
    const file = host ? parseFileQuery(location.search) : null;
    return host && file ? { url: host.url, name: host.name, file } : null;
  }
  function applyRoute(pushBase = false): void {
    filePage = routedFilePage();
    const route = parseRoute(location.pathname);
    const found = route ? hosts.find((h) => h.name === route.host) : undefined;
    if (!route || !found) {
      if (!pushBase) { routeFile = null; routeDrawer = null; select(null); }
      return;
    }
    if (pushBase && !wide && record(history.state ?? {})['detail'] !== true) {
      const fullUrl = location.pathname + location.search;
      history.replaceState({ list: true }, '', '/');
      history.pushState({ detail: true, host: found.name, pane: route.pane }, '', fullUrl);
    }
    routeFile = parseFileQuery(location.search);
    const key = found.name + '|' + route.pane;
    if (routeFile) paneFiles.set(key, routeFile); else paneFiles.delete(key);
    routeDrawer = routeFile ? null : parseDrawerQuery(location.search);
    select({ host: found, pane: route.pane });
  }
  onMount(() => {
    const ctrl = new AbortController();
    const { signal } = ctrl;
    const media = matchMedia('(min-width: 900px)');
    const updateWide = (): void => {
      const wasVisible = listVisible;
      if (wide !== media.matches) cancelTurn();
      wide = media.matches;
      if (!wasVisible && wide && !document.hidden) {
        now = Date.now();
        hosts.forEach((h) => { void pollMetrics(h); });
        void pollQuotas();
      }
    };
    updateWide();
    media.addEventListener('change', updateWide, { signal });
    const wake = (): void => { now = Date.now(); scheduleClock(); hosts.forEach((h) => { void poll(h); void pollMetrics(h); }); void pollQuotas(); };
    const visibility = (): void => {
      if (document.hidden) {
        stopClock(); stopQuotaTimer();
        hosts.forEach((h) => { clearTimeout(h.timer); clearTimeout(h.metricsTimer); });
        releaseAllSticky();
      } else { wake(); }
    };
    const keydown = (e: KeyboardEvent): void => {
      const editing = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement;
      if (!e.defaultPrevented && e.key === 'Escape' && selected && !editing && !hasOpenModal()) back();
    };
    document.addEventListener('visibilitychange', visibility, { signal });
    document.addEventListener('keydown', keydown, { signal });
    window.addEventListener('pagehide', releaseAllSticky, { signal });
    window.addEventListener('pageshow', (e) => { if (e.persisted) wake(); }, { signal });
    window.addEventListener('focus', () => { focused = true; if (!document.hidden) wake(); }, { signal });
    window.addEventListener('blur', () => { focused = false; }, { signal });
    window.addEventListener('popstate', () => { applyRoute(false); }, { signal });
    const detachViewport = attachViewportFit({
      onFit: () => {
        viewportWidth = window.innerWidth;
        if (turn && deck && Math.abs(deck.clientWidth - turn.width) > 1) cancelTurn();
      },
    });
    void (async (): Promise<void> => {
      const peers = await loadInitialPeers(() => stopped);
      if (stopped) return;
      hosts = peers.map(initHost);
      void syncSettingsAcrossHosts(hosts.map((h) => h.url), () => settings).then((synced) => {
        if (!stopped && synced.updatedAt > settings.updatedAt) settings = synced;
      });
      applyRoute(true);
      void publishQuotaCache(); wake();
    })();
    return () => {
      stopped = true; cancelTurn(); clearTimeout(moveErrorTimer); stopClock(); stopQuotaTimer();
      hosts.forEach((h) => { clearTimeout(h.timer); clearTimeout(h.metricsTimer); });
      ctrl.abort(); detachViewport();
    };
  });
</script>

<svelte:head><title>{unread ? `(${unread}) Overlord` : 'Overlord'}</title></svelte:head>
<div id="workspace">
<div id="listpane" data-side={sideMode} class:mobile-rail={mobileRailActive} bind:this={listpane} inert={selected !== null && !wide && !mobileRailActive}>
  <div class="sbar"></div>
  {#if sideMode === 'full'}
    <QuotaBar snapshots={Object.values(quotas)} byHost={quotas} now={quotaNow} columns={quotaColumns} />
    <div class="list-divider" aria-hidden="true"></div>
  {/if}
  <div id="list" bind:this={listEl}>
    <div id="rows">
      <PaneTree {rows} peers={hosts} {knownHosts} {onlineHosts} {now} {codexAccounts} selected={selected ? selected.host.name + selected.pane : ''} busy={moving} rail={sideMode === 'rail'}
        onopen={(peer, pane) => { const host = hosts.find((h) => h.name === peer.name); if (host) open(host,pane); }}
        onmove={movePane} oncreate={requestCreate}>
        {#snippet machineStats(peer)}
          {@const host = hosts.find((h) => h.name === peer.name)}
          {#if host && sideMode !== 'rail'}
            <MachineStats now={metricsNow} metrics={hostMetrics[host.name] ?? null} stale={!isHostOnline(host)} />
          {/if}
        {/snippet}
        {#snippet machineStatus(peer)}
          {@const host = hosts.find((h) => h.name === peer.name)}
          {#if host && isHostFailed(host)}<span title={connectionNotice(host)}>offline</span>{/if}
        {/snippet}
      </PaneTree>
    </div>
    {#if !wide}{@render listToolbar()}{/if}
  </div>
  {#snippet listToolbar()}
      <div class="list-toolbar" class:pinned={wide} class:rail-stack={mobileRailActive} role="toolbar" aria-label="List tools">
      <button type="button" class="list-tool" class:active={settingsOpen} aria-label="Settings" title="Settings" onclick={() => { settingsOpen = true; }}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="3"/>
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
        </svg>
      </button>
      {#if mobileRailActive}
        <button type="button" class="list-tool" aria-label="Home" title="Home" onclick={back}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M3 10.5 12 3l9 7.5"/>
            <path d="M5 9.5V20a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9.5"/>
          </svg>
        </button>
      {/if}
    </div>
  {/snippet}
  {#if wide}{@render listToolbar()}{/if}
</div>
{#if wide}
  <button type="button" class="split-handle" aria-label="Resize sidebar" title="Drag to resize · Double-click to reset" use:bindSplit ondblclick={() => { sideWidth = null; saveSideWidth(null); }} onkeydown={(e) => { if (e.key === 'ArrowLeft') { e.preventDefault(); stepSplit(-20); } else if (e.key === 'ArrowRight') { e.preventDefault(); stepSplit(20); } }}></button>
{/if}
{#if creation}
  <CreateTerminal host={creation.host.name} kind={creation.kind} basis={creation.basis} panes={hostData[creation.host.name]?.sessions ?? []} onclose={() => { creation = null; }} oncreate={createTerminal} />
{/if}
{#if filePage}
  <FilePage url={filePage.url} file={filePage.file} onopen={(file) => { if (filePage) { syncHistory(filePagePath(filePage.name, file), { file: true }); filePage = { ...filePage, file }; } }} onpreview={(preview) => { if (filePage) syncHistory(filePagePath(filePage.name, { ...filePage.file, preview }), { file: true }, true); }} onclose={() => { filePage = null; syncHistory('/', { list: true }); }} />
{/if}
{#if settingsOpen}
  <SettingsModal {settings} theme={loadThemeChoice()} onthemechange={chooseTheme} terminal={loadTerminalChoice()} onterminalchange={chooseTerminal} {syncNote} hosts={hostSummaries} desktop={wide} onchange={updateSettings} onclose={() => { settingsOpen = false; }} />
{/if}
{#if listVisible && moveError}
  <div id="alerts" class="connection-notice" role="status" aria-live="polite">
    <div role="alert">{moveError}</div>
  </div>
{/if}
<div id="terminal-stage" data-theme="terminal" class:with-rail={mobileRailActive} hidden={selected === null} inert={selected === null}><div id="terminal-deck" bind:this={deck}>
{#each pages as target (target.host.url + '|' + target.pane)}
  {@const isCurrent = same(target, selected)}
  {@const isTurning = turn !== null && (same(target, turn.from) || same(target, turn.target))}
  {@const isSliding = turn ? same(target, turn.target) : swipe !== null && same(target, swipe.target)}
  <Detail url={target.host.url} host={target.host.name} pane={target.pane} session={hostData[target.host.name]?.sessions.find((s) => s.pane === target.pane) ?? null} online={isHostOnline(target.host)} connectionNotice={connectionNotice(target.host)} {wide}
    onback={back} onnavigate={navigate} entryDirection={isSliding ? turn?.direction??swipe?.direction ?? 0 : entryDirection}
    rotationOffset={isTurning && turn ? (same(target, turn.from) ? turn.offset : turn.direction * turn.width + turn.offset) : undefined}
    preview={!isCurrent && (isTurning || isSliding)} parked={!isCurrent && !isTurning && !isSliding} sliding={isSliding} slideOffset={isSliding && swipe && !swipe.committed ? swipe.direction * swipe.width + swipe.offset : 0} slideDragging={turn!==null||isSliding && swipe?.dragging === true}
    onswipe={(offset,width,dragging) => { previewSwipe(target,offset,width,dragging); }} onarrived={() => { arrived(target); }}
    canPrevious={isCurrent && navigationIndex >= 0 && navigation.length > 1} canNext={isCurrent && navigationIndex >= 0 && navigation.length > 1} {registerClose}
    vkbOpen={vkbVisible && VkbComponent !== null} {vkbControl}
    onvkbcontrol={(next) => { vkbControl = next; }} onvkbopen={() => { vkbOpen = true; }} onvkbflush={flushVkb} {registerVkb}
    termFontSize={typo.termFontSize} termLineHeight={typo.termLineHeight}
    routeFile={isCurrent ? routeFile : null} routeDrawer={isCurrent ? routeDrawer : null} onfilechange={(file, replace) => { updateFileUrl(target, file, replace); }} ondrawerchange={(drawer, replace) => { updateDrawerUrl(target, drawer, replace); }} />
{/each}
</div>
</div>
</div>
{#if vkbVisible && VkbComponent}
  <div class="vkb-dock">
    {#if voiceOpen && selected}
      <VoiceComposer bind:this={voiceRef} hosts={hostSummaries} voiceHosts={settings.voiceHosts} language={settings.voiceLanguage} keywords={settings.voiceKeywords}
        recentSent={voiceLastSent[selected.host.name + '|' + selected.pane] ?? ''}
        session={hostData[selected.host.name]?.sessions.find((s) => s.pane === selected?.pane) ?? null}
        onflush={() => { vkb?.flush(); }} onsend={sendVoice} onclose={() => { voiceOpen = false; }} />
    {/if}
    <VkbComponent bind:this={vkb}
      disabled={field === null && (!selected || !isHostOnline(selected.host) || !hostData[selected.host.name]?.sessions.some((s) => s.pane === selected?.pane))}
      control={vkbControl}
      oncontrol={() => { vkb?.flush(); vkbControl = !vkbControl; }}
      oncopy={() => { void (field ?? activeVkb())?.copy(); }}
      onpaste={() => { void vkbTarget()?.paste(); }}
      onhide={() => { vkb?.flush(); if (field) field.node.blur(); else { voiceOpen = false; vkbOpen = false; } }}
      ontext={(value, ime) => { releaseControl(); vkbTarget()?.text(value, ime); }}
      onkey={(k) => { releaseControl(); vkbTarget()?.key(k); }}
      oncompose={(text) => { vkbTarget()?.compose(text); }}
      onmenu={(id) => { vkb?.flush(); if (id === 'voice') voiceOpen = true; else if (id === 'settings') settingsOpen = true; else if (id === 'files') activeVkb()?.files(); else location.reload(); }} />
  </div>
{/if}

<style>
  .list-toolbar { flex:none; display:flex; align-items:center; justify-content:center; gap:8px; margin-top:8px; padding:5px 0; border-top:1px solid var(--line); }
  .list-toolbar.pinned { margin-top:0; padding:5px var(--sr) max(5px, var(--sb)) var(--sl); background:var(--bg); }
  .list-toolbar.rail-stack { flex-direction:column; gap:6px; padding:6px 0; }
  .list-tool { width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:var(--r-control); background:var(--row); box-shadow:var(--raised); color:var(--dim); }
  .list-tool.active { background:var(--accent-wash); color:var(--work); }
  .list-tool:active { background:var(--surface-hi); color:var(--fg); }
</style>
