<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Detail, { type VkbHandler } from './Detail.svelte';
  import PaneTree from './PaneTree.svelte';
  import CreateTerminal from './CreateTerminal.svelte';
  import SettingsModal from './SettingsModal.svelte';
  import KeyboardDock from './KeyboardDock.svelte';
  import ListToolbar from './ListToolbar.svelte';
  import FilePage from './FilePage.svelte';
  import MachineOverview from './MachineOverview.svelte';
  import MachineStats from './MachineStats.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import { Deck, same } from './deck.svelte.ts';
  import { Fleet, type NewTerminal, type Selection } from './fleet.svelte.ts';
  import { QuotaFeed } from './quota-feed.svelte.ts';
  import { chooseTerminal, chooseTheme, loadTerminalChoice, loadThemeChoice } from './theme';
  import { loadGrouping, saveGrouping, treeOrder, selectionDirection } from './tree-order';
  import { filePagePath, layListUnder, parseDrawerQuery, parseFilePage, parseFileQuery, parseRoute, syncHistory, terminalPath, wentBack, type DrawerRoute, type FileRoute } from './route';
  import { attachSplitHandle, clampSideWidth, DEFAULT_SIDE_WIDTH, loadSideWidth, RAIL_SIDE_WIDTH, saveSideWidth, sidebarMode } from './split-pane';
  import { activeTypography, loadLocalSettings, pushSettingsToHosts, rebaseSettings, saveLocalSettings, syncSettingsAcrossHosts, type AppSettings } from './settings';
  import { attachQuotaAlignment, attachViewportFit } from './viewport';
  import { hasOpenModal, isCoarsePointer, prefersReducedMotion } from './dom-guards';
  import { codexAccountNumbers } from './quotas';
  import { record, type Peer, type Session } from './protocol';
  import { onNotificationTap, renewPush } from './push';
  import { updateFavicon } from './favicon';
  import { countUnreadSessions, hasShortRunningTask, isHostFailed, isHostOnline, loadInitialPeers, type Host } from './host-state';
  const touch = isCoarsePointer();
  let selected = $state<Selection | null>(null), wide = $state(false), focused = $state(document.hasFocus());
  const fleet: Fleet = new Fleet({ touch, selected: () => selected, listVisible: () => listVisible, statsVisible: () => statsVisible, focused: () => focused, counting: () => hasShortTask, apart: () => filePage !== null });
  const quotas: QuotaFeed = new QuotaFeed(fleet, () => listVisible);
  const metricsNow = $derived(Math.floor(fleet.now / 5000) * 5000);
  const quotaNow = $derived(Math.floor(fleet.now / 30_000) * 30_000);
  let filePage = $state.raw<{ url: string; name: string; file: FileRoute } | null>(null), routeFile = $state<FileRoute | null>(null), routeDrawer = $state<DrawerRoute | null>(null); const paneFiles = new Map<string, FileRoute>(), savedFile = (h: string, p: string): FileRoute | null => paneFiles.get(h + '|' + p) ?? null;
  let settings = $state<AppSettings>(loadLocalSettings()), settingsOpen = $state(false), syncNote = $state('');
  const hostSummaries = $derived(fleet.hosts.map((h) => ({ name: h.name, url: h.url, online: isHostOnline(h) })));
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
    if (statsVisible && !document.hidden) fleet.hosts.forEach((h) => { if (!h.metricsTimer && !h.metricsBusy) void fleet.pollMetrics(h); });
  });
  const bindSplit = (node: HTMLElement): { destroy: () => void } => attachSplitHandle(node, (w) => { sideWidth = w; });
  function stepSplit(delta: number): void {
    const cur = sideWidth ?? DEFAULT_SIDE_WIDTH;
    const next = clampSideWidth(cur <= RAIL_SIDE_WIDTH && delta > 0 ? 110 : cur + delta, window.innerWidth);
    sideWidth = next;
    saveSideWidth(next);
  }
  // The quota summary's 5h, 7d and month columns stand exactly above the CPU, GPU and
  // MEM columns of the machines below, or in line with the messages where the machines are
  // listed up here. Both belong to the tree's own grid, whose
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
  $effect(() => { void fleet.hosts.length; void wide; void grouping; void rows.length; void Object.values(quotas.byHost); void typo.uiScale; if (listVisible) quotaAligner?.align(); });
  const codexAccounts = $derived(codexAccountNumbers(quotas.byHost, quotaNow));
  const rows = $derived(fleet.hosts.flatMap((h) => (fleet.sessions[h.name]?.sessions ?? []).map((s) => ({ h, s, live: isHostOnline(h) }))));
  const hasShortTask = $derived(listVisible && hasShortRunningTask(rows, fleet.now));
  $effect(() => { void hasShortTask; void listVisible; fleet.scheduleClock(); return () => { fleet.stopClock(); }; });
  const knownHosts = $derived(new Set(fleet.hosts.filter((h) => fleet.sessions[h.name] != null).map((h) => h.name))), onlineHosts = $derived(new Set(fleet.hosts.filter(isHostOnline).map((h) => h.name)));
  let grouping = $state(loadGrouping());
  const navigation = $derived(treeOrder(rows, fleet.hosts, grouping));
  const navigationIndex = $derived(navigation.findIndex((row) => row.h.name === selected?.host.name && row.s.pane === selected?.pane));
  const noticeOf = (target: Selection): string => fleet.notice(target.host) || (fleet.sessions[target.host.name] && !sessionOf(target) ? `${target.host.name}: This terminal has closed` : '');
  const sessionOf = (target: Selection): Session | null => fleet.sessions[target.host.name]?.sessions.find((s) => s.pane === target.pane) ?? null;
  const deck = new Deck(fleet, { selected: () => selected, navigation: () => navigation, index: () => navigationIndex });
  const unread = $derived(countUnreadSessions(fleet.hosts.map((h) => ({ online: isHostOnline(h), sessions: fleet.sessions[h.name]?.sessions }))));
  $effect(() => { updateFavicon(unread); });
  let creation = $state<{ host: Host; kind: 'window' | 'pane'; basis: Session | null } | null>(null);
  function requestCreate(peer: Peer, kind: 'window' | 'pane', basis: Session | null): void {
    const host = fleet.byName(peer.name);
    if (host && isHostOnline(host) && !fleet.moving) { noteOpener(); creation = { host, kind, basis }; }
  }
  async function createTerminal(options: NewTerminal): Promise<void> {
    const asked = creation;
    if (!asked) return;
    const { host } = asked, before = selected;
    if (before?.host.name === host.name) select(null);
    const pane = await fleet.create(host, options).catch((e: unknown) => { if (!selected && creation === asked) select(before); throw e; });
    // Whoever has gone elsewhere meanwhile is not called back.
    if (creation !== asked) return;
    creation = null;
    open(host, pane);
  }
  const detailClosers = new Map<string, (keepSize?: boolean) => void>();
  function registerClose(key: string, close: (keepSize?: boolean) => void): () => void {
    detailClosers.set(key, close);
    return () => { if (detailClosers.get(key) === close) detailClosers.delete(key); };
  }
  let vkbOpen = $state(true), vkbControl = $state(false), vkbShown = $state(false), dock = $state<KeyboardDock>(), readingIn = $state('');
  const flushVkb = (): void => { dock?.flush(); };
  const vkbHandlers = new Map<string, VkbHandler>();
  function registerVkb(key: string, handler: VkbHandler): () => void {
    vkbHandlers.set(key, handler);
    return () => { if (vkbHandlers.get(key) === handler) vkbHandlers.delete(key); };
  }
  const activeVkb = (): VkbHandler | undefined => (selected ? vkbHandlers.get(selected.host.url + '|' + selected.pane) : undefined);
  function select(next: Selection | null, direction: -1 | 0 | 1 = 0): void {
    if (selected?.host.url === next?.host.url && selected?.pane === next?.pane) return;
    flushVkb();
    vkbControl = false;
    const switching = next !== null;
    if (selected) detailClosers.get(selected.host.url + '|' + selected.pane)?.(switching);
    if (!switching) fleet.releaseViewports();
    deck.enter(next, direction);
    selected = next;
    if (next) fleet.markSeen(next.host, next.pane);
    else if (!document.hidden) { fleet.askAll(); void quotas.poll(); }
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
    select(target, animate ? direction : 0);
    if (animate) deck.turnTo(from, target, direction);
    syncHistory(terminalPath(h.name, pane, routeFile, routeDrawer), { detail: true, host: h.name, pane });
  }
  /** Goes where a notification leads, if this page can by itself. */
  function openPath(path: string): boolean {
    const route = parseRoute(path), host = route ? fleet.byName(route.host) : undefined;
    if (!route || !host || filePage) return false;
    closeDialog();
    open(host, route.pane);
    return true;
  }
  function navigate(direction: -1 | 1): void {
    const next = deck.neighbor(direction);
    if (!next) return;
    routeDrawer = null; routeFile = savedFile(next.host.name, next.pane);
    deck.commit(next);
    select(next, direction);
    syncHistory(terminalPath(next.host.name, next.pane, routeFile), { detail: true, host: next.host.name, pane: next.pane });
  }
  /** On the way to the list, past the terminals that were open before. */
  let leaving = false;
  let leavingTimer: ReturnType<typeof setTimeout> | undefined;
  function goList(): void { leaving = false; clearTimeout(leavingTimer); select(null); syncHistory('/', { list: true }, true); }
  function back(): void {
    routeFile = null; routeDrawer = null;
    if (record(history.state ?? {})['detail'] !== true) { goList(); return; }
    leaving = true;
    history.back();
    clearTimeout(leavingTimer);
    leavingTimer = setTimeout(() => { if (leaving && !fleet.stopped) goList(); }, 1000);
  }

  let settingsPushSeq = 0;
  /** When this page made its own changes, which a slow host may still tell of after the next one. */
  const ownStamps = new Set<number>();
  let base: AppSettings | undefined, syncing = 0;
  /** A change is sent as a whole, so it has to start from what the other devices last chose. */
  async function syncSettings(): Promise<void> {
    // Runs that overlap share it: what one has adopted is no change of this page to the other.
    if (!syncing++) base = $state.snapshot(settings);
    const adopt = (found: AppSettings): void => {
      if (!base || fleet.stopped || found.updatedAt <= base.updatedAt || ownStamps.has(found.updatedAt)) return;
      const mine = $state.snapshot(settings), changed = mine.updatedAt !== base.updatedAt;
      const next = changed ? rebaseSettings(base, mine, found) : found;
      base = found;
      if (changed) { updateSettings(next); return; }
      settings = next;
      saveLocalSettings(next);
    };
    try {
      adopt(await syncSettingsAcrossHosts(fleet.hosts.map((h) => h.url), () => settings, adopt));
    } finally {
      syncing--;
    }
  }
  /** What had the keyboard when a dialog opened. */
  let dialogFrom: HTMLElement | null = null;
  const dialogOpen = $derived(settingsOpen || creation !== null);
  function noteOpener(): void { dialogFrom = document.activeElement instanceof HTMLElement ? document.activeElement : null; }
  function closeDialog(): void {
    settingsOpen = false; creation = null;
    const from = dialogFrom;
    void tick().then(() => {
      if (selected) activeVkb()?.focus();
      if (document.activeElement && document.activeElement !== document.body) return;
      from?.focus();
      // The actions of a row are put away by now.
      if (document.activeElement !== from) from?.closest('.swipe-row')?.querySelector<HTMLElement>('.swipe-content button')?.focus();
    });
  }
  /** The browser went back or forward. From a dialog that leads out of it, not to another page behind it. */
  function traveled(): void {
    const back = wentBack(), dialog = settingsOpen || creation !== null;
    if (leaving) { goList(); return; }
    if (dialog) closeDialog();
    if (dialog && back) history.forward(); else applyRoute(false);
  }
  function openSettings(): void { noteOpener(); settingsOpen = true; void syncSettings(); }
  function updateSettings(next: AppSettings): void {
    settings = next;
    ownStamps.add(next.updatedAt);
    saveLocalSettings(next);
    const urls = fleet.hosts.map((h) => h.url);
    if (!urls.length) return;
    const seq = ++settingsPushSeq;
    syncNote = 'Syncing…';
    void pushSettingsToHosts(urls, next).then((ok) => {
      if (seq === settingsPushSeq) syncNote = `Synced to ${ok}/${urls.length} hosts`;
    });
  }
  /** `/f/<host>?file=…`: a file of a known host, on a page that belongs to no terminal. */
  function routedFilePage(): { url: string; name: string; file: FileRoute } | null {
    const name = parseFilePage(location.pathname), host = name === null ? undefined : fleet.byName(name);
    const file = host ? parseFileQuery(location.search) : null;
    return host && file ? { url: host.url, name: host.name, file } : null;
  }
  function applyRoute(pushBase = false): void {
    filePage = routedFilePage();
    const route = parseRoute(location.pathname);
    const found = route ? fleet.byName(route.host) : undefined;
    if (!route || !found) {
      if (!pushBase) { routeFile = null; routeDrawer = null; select(null); }
      return;
    }
    if (pushBase && !wide && record(history.state ?? {})['detail'] !== true) {
      layListUnder({ detail: true, host: found.name, pane: route.pane });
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
      if (wide !== media.matches) deck.cancelTurn();
      wide = media.matches;
      if (!wasVisible && wide && !document.hidden) {
        fleet.now = Date.now();
        fleet.hosts.forEach((h) => { void fleet.pollMetrics(h); });
        void quotas.poll();
      }
    };
    updateWide();
    media.addEventListener('change', updateWide, { signal });
    const wake = (): void => { fleet.askAll(); fleet.scheduleClock(); void quotas.poll(); };
    const release = (): void => { fleet.releaseViewports(); };
    const visibility = (): void => {
      if (!document.hidden) { wake(); void syncSettings(); return; }
      fleet.pause(); quotas.stop(); release();
    };
    const keydown = (e: KeyboardEvent): void => {
      const editing = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement;
      if (!e.defaultPrevented && e.key === 'Escape' && selected && !editing && !hasOpenModal()) back();
    };
    fleet.presence.attach(signal);
    onNotificationTap(openPath, signal);
    document.addEventListener('visibilitychange', visibility, { signal });
    document.addEventListener('keydown', keydown, { signal });
    window.addEventListener('pagehide', release, { signal });
    window.addEventListener('pageshow', (e) => { if (e.persisted) wake(); }, { signal });
    window.addEventListener('focus', () => { focused = true; if (!document.hidden) { fleet.presence.note(); wake(); } }, { signal });
    window.addEventListener('blur', () => { focused = false; fleet.lookedAway(); }, { signal });
    window.addEventListener('popstate', traveled, { signal });
    const detachViewport = attachViewportFit({
      onFit: () => {
        viewportWidth = window.innerWidth;
        deck.resized();
      },
    });
    void (async (): Promise<void> => {
      const peers = await loadInitialPeers(() => fleet.stopped);
      if (fleet.stopped) return;
      fleet.add(peers); quotas.restore();
      void syncSettings();
      applyRoute(true);
      void quotas.publish(); wake(); void renewPush();
    })();
    return () => {
      fleet.stop(); quotas.stop(); deck.cancelTurn();
      ctrl.abort(); detachViewport();
    };
  });
</script>

<svelte:head><title>{unread ? `(${unread}) Overlord` : 'Overlord'}</title></svelte:head>
<div id="workspace">
<div id="listpane" data-side={sideMode} class:mobile-rail={mobileRailActive} bind:this={listpane} class:covered={selected !== null && !wide && !mobileRailActive} inert={dialogOpen || (selected !== null && !wide && !mobileRailActive)}>
  <div class="sbar"></div>
  {#if sideMode === 'full'}
    <QuotaBar snapshots={Object.values(quotas.byHost)} byHost={quotas.byHost} now={quotaNow} columns={quotaColumns} />
  {/if}
  {#if grouping === 'project' && sideMode !== 'rail'}
    <MachineOverview now={metricsNow} columns={quotaColumns} divided={sideMode === 'full'} machines={fleet.hosts.map((h) => ({ name: h.name, online: isHostOnline(h), metrics: fleet.metrics[h.name] ?? null, notice: fleet.notice(h) }))} />
  {/if}
  {#if sideMode === 'full' || (grouping === 'project' && sideMode !== 'rail')}<div class="list-divider" aria-hidden="true"></div>{/if}
  <div id="list" bind:this={listEl}>
    <div id="rows">
      <PaneTree {rows} peers={fleet.hosts} {knownHosts} {onlineHosts} now={fleet.now} {codexAccounts} selected={selected ? selected.host.name + selected.pane : ''} busy={fleet.moving} rail={sideMode === 'rail'} {grouping} held={fleet.hosts.flatMap((h) => fleet.sessions[h.name]?.held ?? [])}
        onopen={(peer, pane) => { const host = fleet.byName(peer.name); if (host) open(host,pane); }}
        onmove={(peer, source, target, mode) => fleet.move(peer, { source, target, mode })} oncreate={requestCreate}>
        {#snippet machineStats(peer)}
          {@const host = fleet.byName(peer.name)}
          {#if host && sideMode !== 'rail'}
            <MachineStats now={metricsNow} metrics={fleet.metrics[host.name] ?? null} stale={!isHostOnline(host)} />
          {/if}
        {/snippet}
        {#snippet machineStatus(peer)}
          {@const host = fleet.byName(peer.name)}
          {#if host && isHostFailed(host)}<span title={fleet.notice(host)}>offline</span>{/if}
        {/snippet}
      </PaneTree>
    </div>
    {#if !wide}{@render listToolbar()}{/if}
  </div>
  {#snippet listToolbar()}
    <ListToolbar {wide} rail={mobileRailActive} aboveKeyboard={vkbShown} {settingsOpen} {grouping} ongroup={(by) => { grouping = by; saveGrouping(by); }} onsettings={openSettings} onhome={back} />
  {/snippet}
  {#if wide}{@render listToolbar()}{/if}
</div>
{#if wide}
  <button type="button" class="split-handle" inert={dialogOpen} aria-label="Resize sidebar" title="Drag to resize · Double-click to reset" use:bindSplit ondblclick={() => { sideWidth = null; saveSideWidth(null); }} onkeydown={(e) => { if (e.key === 'ArrowLeft') { e.preventDefault(); stepSplit(-20); } else if (e.key === 'ArrowRight') { e.preventDefault(); stepSplit(20); } }}></button>
{/if}
{#if creation}
  <CreateTerminal host={creation.host.name} kind={creation.kind} basis={creation.basis} panes={fleet.sessions[creation.host.name]?.sessions ?? []} onclose={closeDialog} oncreate={createTerminal} />
{/if}
{#if filePage}
  <FilePage url={filePage.url} file={filePage.file} onopen={(file) => { if (filePage) { syncHistory(filePagePath(filePage.name, file), { file: true }); filePage = { ...filePage, file }; } }} onpreview={(preview) => { if (filePage) syncHistory(filePagePath(filePage.name, { ...filePage.file, preview }), { file: true }, true); }} onclose={() => { filePage = null; syncHistory('/', { list: true }); fleet.askAll(); }} />
{/if}
{#if settingsOpen}
  <SettingsModal {settings} theme={loadThemeChoice()} onthemechange={chooseTheme} terminal={loadTerminalChoice()} onterminalchange={chooseTerminal} {syncNote} hosts={hostSummaries} desktop={wide} onchange={updateSettings} onclose={closeDialog} />
{/if}
{#if listVisible && fleet.moveError}
  <div id="alerts" class="connection-notice" role="status" aria-live="polite">
    <div role="alert">{fleet.moveError}</div>
  </div>
{/if}
<div id="terminal-stage" data-theme="terminal" class:with-rail={mobileRailActive} hidden={selected === null} inert={selected === null || dialogOpen}><div id="terminal-deck" bind:this={deck.node}>
{#each deck.pages as target (target.host.url + '|' + target.pane)}
  {@const current = deck.current(target)}
  <Detail url={target.host.url} host={target.host.name} pane={target.pane} session={sessionOf(target)} online={isHostOnline(target.host)} connectionNotice={noticeOf(target)} {wide}
    preview={deck.preview(target)} parked={deck.parked(target)} sliding={deck.sliding(target)} entryDirection={deck.entryDirection(target)}
    rotationOffset={deck.rotationOffset(target)} slideOffset={deck.slideOffset(target)} slideDragging={deck.slideDragging(target)}
    onback={back} onnavigate={navigate}
    onswipe={(offset,width,dragging) => { deck.drag(target,offset,width,dragging); }} onarrived={() => { deck.arrived(target); }}
    canPrevious={current && navigationIndex >= 0 && navigation.length > 1} canNext={current && navigationIndex >= 0 && navigation.length > 1} {registerClose}
    vkbOpen={vkbShown} {vkbControl}
    onvkbcontrol={(next) => { vkbControl = next; }} onvkbopen={() => { vkbOpen = true; }} onvkbflush={flushVkb} {registerVkb}
    onreading={(reading) => { const key = target.host.name + '|' + target.pane; if (reading) readingIn = key; else if (readingIn === key) readingIn = ''; }}
    termFontSize={typo.termFontSize} termLineHeight={typo.termLineHeight}
    routeFile={current ? routeFile : null} routeDrawer={current ? routeDrawer : null} onfilechange={(file, replace) => { updateFileUrl(target, file, replace); }} ondrawerchange={(drawer, replace) => { updateDrawerUrl(target, drawer, replace); }} />
{/each}
</div>
</div>
</div>
{#if touch}
  <KeyboardDock bind:this={dock} bind:open={vkbOpen} bind:control={vkbControl} bind:shown={vkbShown} reading={readingIn !== ''}
    target={selected ? selected.host.name + '|' + selected.pane : ''} session={selected && sessionOf(selected)} online={selected !== null && isHostOnline(selected.host)}
    {settings} hosts={hostSummaries} handler={activeVkb} onsettings={openSettings} />
{/if}
