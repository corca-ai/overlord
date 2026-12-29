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
  import { Deck } from './deck.svelte.ts';
  import { Fleet, type Selection } from './fleet.svelte.ts';
  import { QuotaFeed } from './quota-feed.svelte.ts';
  import { chooseTerminal, chooseTheme, loadTerminalChoice, loadThemeChoice } from './theme';
  import { loadGrouping, saveGrouping, treeOrder } from './tree-order';
  import { Pages } from './pages.svelte.ts';
  import { SettingsSync } from './settings-sync.svelte.ts';
  import { attachSplitHandle, clampSideWidth, DEFAULT_SIDE_WIDTH, loadSideWidth, RAIL_SIDE_WIDTH, saveSideWidth, sidebarMode } from './split-pane';
  import { activeTypography } from './settings';
  import { attachQuotaAlignment, attachViewportFit } from './viewport';
  import { hasOpenModal, isCoarsePointer, prefersReducedMotion } from './dom-guards';
  import { codexAccountNumbers } from './quotas';
  import type { Peer, Session } from './protocol';
  import { onNotificationTap, renewPush } from './push';
  import { updateFavicon } from './favicon';
  import { countUnreadSessions, hasShortRunningTask, isHostFailed, isHostOnline, loadInitialPeers } from './host-state';
  const touch = isCoarsePointer();
  let wide = $state(false), focused = $state(document.hasFocus());
  const fleet: Fleet = new Fleet({ touch, selected: () => pages.selected, listVisible: () => listVisible, statsVisible: () => statsVisible, focused: () => focused, counting: () => hasShortTask, apart: () => pages.alone !== null });
  const deck: Deck = new Deck(fleet, { selected: () => pages.selected, navigation: () => navigation, index: () => navigationIndex });
  const pages: Pages = new Pages({
    fleet, deck, navigation: () => navigation, index: () => navigationIndex, wide: () => wide,
    turns: () => (wide || mobileRailActive) && !prefersReducedMotion(),
    left: (from, switching) => {
      flushVkb();
      vkbControl = false;
      if (from) detailClosers.get(from.host.url + '|' + from.pane)?.(switching);
    },
    listed: () => { fleet.askAll(); void quotas.poll(); },
    dialogClosed: giveBack,
  });
  const { selected, dialogOpen } = $derived(pages);
  const quotas: QuotaFeed = new QuotaFeed(fleet, () => listVisible);
  const metricsNow = $derived(Math.floor(fleet.now / 5000) * 5000);
  const quotaNow = $derived(Math.floor(fleet.now / 30_000) * 30_000);
  const sync = new SettingsSync(() => fleet.hosts.map((h) => h.url), () => fleet.stopped);
  const settings = $derived(sync.current);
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
  const unread = $derived(countUnreadSessions(fleet.hosts.map((h) => ({ online: isHostOnline(h), sessions: fleet.sessions[h.name]?.sessions }))));
  $effect(() => { updateFavicon(unread); });
  function requestCreate(peer: Peer, kind: 'window' | 'pane', basis: Session | null): void {
    noteOpener();
    pages.askToCreate(fleet.byName(peer.name), kind, basis);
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
  /** What had the keyboard when a dialog opened. */
  let dialogFrom: HTMLElement | null = null;
  function noteOpener(): void { dialogFrom = document.activeElement instanceof HTMLElement ? document.activeElement : null; }
  function giveBack(): void {
    const from = dialogFrom;
    void tick().then(() => {
      if (selected) activeVkb()?.focus();
      if (document.activeElement && document.activeElement !== document.body) return;
      from?.focus();
      // The actions of a row are put away by now.
      if (document.activeElement !== from) from?.closest('.swipe-row')?.querySelector<HTMLElement>('.swipe-content button')?.focus();
    });
  }
  function openSettings(): void { noteOpener(); pages.settings = true; void sync.sync(); }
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
      if (!document.hidden) { wake(); void sync.sync(); return; }
      fleet.pause(); quotas.stop(); release();
    };
    const keydown = (e: KeyboardEvent): void => {
      const editing = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement;
      if (!e.defaultPrevented && e.key === 'Escape' && selected && !editing && !hasOpenModal()) pages.back();
    };
    fleet.presence.attach(signal);
    onNotificationTap(pages.openPath, signal);
    document.addEventListener('visibilitychange', visibility, { signal });
    document.addEventListener('keydown', keydown, { signal });
    window.addEventListener('pagehide', release, { signal });
    window.addEventListener('pageshow', (e) => { if (e.persisted) wake(); }, { signal });
    window.addEventListener('focus', () => { focused = true; if (!document.hidden) { fleet.presence.note(); wake(); } }, { signal });
    window.addEventListener('blur', () => { focused = false; fleet.lookedAway(); }, { signal });
    window.addEventListener('popstate', pages.traveled, { signal });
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
      void sync.sync();
      pages.follow(true);
      void quotas.publish(); wake(); void renewPush();
    })();
    return () => {
      fleet.stop(); quotas.stop(); deck.cancelTurn(); pages.stop();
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
        onopen={(peer, pane) => { const host = fleet.byName(peer.name); if (host) pages.open(host, pane); }}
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
    <ListToolbar {wide} rail={mobileRailActive} aboveKeyboard={vkbShown} settingsOpen={pages.settings} {grouping} ongroup={(by) => { grouping = by; saveGrouping(by); }} onsettings={openSettings} onhome={() => { pages.back(); }} />
  {/snippet}
  {#if wide}{@render listToolbar()}{/if}
</div>
{#if wide}
  <button type="button" class="split-handle" inert={dialogOpen} aria-label="Resize sidebar" title="Drag to resize · Double-click to reset" use:bindSplit ondblclick={() => { sideWidth = null; saveSideWidth(null); }} onkeydown={(e) => { if (e.key === 'ArrowLeft') { e.preventDefault(); stepSplit(-20); } else if (e.key === 'ArrowRight') { e.preventDefault(); stepSplit(20); } }}></button>
{/if}
{#if pages.creation}
  {@const { host, kind, basis } = pages.creation}
  <CreateTerminal host={host.name} {kind} {basis} panes={fleet.sessions[host.name]?.sessions ?? []} onclose={() => { pages.closeDialog(); }} oncreate={(options) => pages.create(options)} />
{/if}
{#if pages.alone}
  {@const { url, file } = pages.alone}
  <FilePage {url} {file} onopen={(next) => { pages.turnPage(next); }} onpreview={(preview) => { pages.turnPage({ ...file, preview }, true); }} onclose={() => { pages.closePage(); }} />
{/if}
{#if pages.settings}
  <SettingsModal {settings} theme={loadThemeChoice()} onthemechange={chooseTheme} terminal={loadTerminalChoice()} onterminalchange={chooseTerminal} syncNote={sync.note} hosts={hostSummaries} desktop={wide} onchange={sync.change} onclose={() => { pages.closeDialog(); }} />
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
    onback={() => { pages.back(); }} onnavigate={(direction) => { pages.turn(direction); }}
    onswipe={(offset,width,dragging) => { deck.drag(target,offset,width,dragging); }} onarrived={() => { deck.arrived(target); }}
    canPrevious={current && navigationIndex >= 0 && navigation.length > 1} canNext={current && navigationIndex >= 0 && navigation.length > 1} {registerClose}
    vkbOpen={vkbShown} {vkbControl}
    onvkbcontrol={(next) => { vkbControl = next; }} onvkbopen={() => { vkbOpen = true; }} onvkbflush={flushVkb} {registerVkb}
    onreading={(reading) => { const key = target.host.name + '|' + target.pane; if (reading) readingIn = key; else if (readingIn === key) readingIn = ''; }}
    termFontSize={typo.termFontSize} termLineHeight={typo.termLineHeight}
    routeFile={current ? pages.file : null} routeDrawer={current ? pages.drawer : null} onfilechange={(file, replace) => { pages.showFile(target, file, replace); }} ondrawerchange={(drawer, replace) => { pages.showDrawer(target, drawer, replace); }} />
{/each}
</div>
</div>
</div>
{#if touch}
  <KeyboardDock bind:this={dock} bind:open={vkbOpen} bind:control={vkbControl} bind:shown={vkbShown} reading={readingIn !== ''}
    target={selected ? selected.host.name + '|' + selected.pane : ''} session={selected && sessionOf(selected)} online={selected !== null && isHostOnline(selected.host)}
    {settings} hosts={hostSummaries} handler={activeVkb} onsettings={openSettings} />
{/if}
