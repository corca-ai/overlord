<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { visibleFraction, cubeTransform, cubeEase, clippedFraction, MOVE_MS } from './swipe-motion';
  import { terminalSwipe } from './terminal-swipe';
  import { watchScreen, type ScreenWatch } from './live-screen';
  import { api, errorMessage, headers, isTransientError, isViewerLost, type Session, type Snapshot, type StreamStatus } from './protocol';
  import { base } from './format';
  import { gestures } from './gestures';
  import DetailOverlays from './DetailOverlays.svelte';
  import DetailToolbar from './DetailToolbar.svelte';
  import RecentLinksRail from './RecentLinksRail.svelte';
  import { terminalInput, type SendResult, type TerminalCommand } from './terminal-input';
  import { readClipboard, uploadImage, type Clip } from './clipboard-paste';
  import { awaitingEcho } from './ansi';
  import { typeWithoutAlt } from './field-typing';
  import { KnownFiles, ScreenLinks } from './file-links.svelte.ts';
  import { FilePanel } from './file-panel.svelte.ts';
  import { growFile, shrinkFile } from './grow';
  import HeadlessLog from './HeadlessLog.svelte';
  import Preview from './Preview.svelte';
  import FileDrawer from './FileDrawer.svelte';
  import type { DrawerRoute, FileRoute } from './route'; import { resumeRoute } from './drawer-memory';
  import type { SnapshotView } from './terminal';
  import { screenWraps, TerminalCopy, type CopyNote, type Mark } from './terminal-copy';
  import { buildPaintFrame, detailNotice, holdTouchSelection, isViewportSettled, samePaintFrame, shouldWaitForResize, type PaintFrame, postKeys } from './detail-logic';
  import { attachRightSplitHandle, DEFAULT_RIGHT_PCT, loadRightPct, saveRightPct } from './split-pane';
  import { hasOpenModal, isCoarsePointer, prefersReducedMotion } from './dom-guards';
  export interface VkbHandler { send: (value: string) => void; text: (value: string, ime?: boolean) => void; key: (k: string) => unknown; compose: (text: string) => void; copy: () => void; paste: () => void; files: () => void; focus: () => void }
  interface Props { rotationOffset?:number|undefined; connectionNotice: string; preview: boolean; parked?: boolean; sliding: boolean; slideOffset: number; slideDragging: boolean; onswipe: (offset:number,width:number,dragging:boolean) => void; onarrived: () => void; entryDirection: -1 | 0 | 1; canPrevious: boolean; canNext: boolean; url: string; host: string; pane: string; session: Session | null; online: boolean; wide: boolean; onback: () => void; onnavigate: (direction: -1 | 1) => void; registerClose: (key: string, close: (keepSize?: boolean) => void) => () => void; /** A document that is only read has taken the terminal's place. */ onreading?: (reading: boolean) => void; vkbOpen?: boolean; vkbControl?: boolean; onvkbcontrol?: (next: boolean) => void; onvkbopen?: () => void; onvkbflush?: () => void; registerVkb?: (key: string, handler: VkbHandler) => () => void; termFontSize?: number; termLineHeight?: number; routeFile?: FileRoute | null; routeDrawer?: DrawerRoute | null; onfilechange?: (file: FileRoute | null, replace?: boolean) => void; ondrawerchange?: (drawer: DrawerRoute | null, replace?: boolean) => void }
  let { rotationOffset, connectionNotice, preview, parked = false, sliding, slideOffset, slideDragging, onswipe, onarrived, entryDirection, canPrevious, canNext, url, host, pane, session, online, wide, onback, onnavigate, registerClose, vkbOpen = false, vkbControl = false, onvkbcontrol, onvkbopen, onvkbflush, onreading, registerVkb, termFontSize = 12, termLineHeight = 1, routeFile = null, routeDrawer = null, onfilechange, ondrawerchange }: Props = $props();
  // Fit the active real PTY to the available surface using native font metrics and adaptive columns.
  let showContext = $state(true), dragX = $state(0), swiping = $state(false);
  const faceOffset=$derived(rotationOffset??(sliding?slideOffset:dragX));
  const clickRotating=$derived(rotationOffset!==undefined);
  const transforming = $derived(faceOffset !== 0 || swiping || sliding || clickRotating);
  let exitDirection = $state<-1 | 0 | 1>(0), page = $state<HTMLElement>();
  let contextTimer: ReturnType<typeof setTimeout> | undefined;
  const pageWidth = (): number => page?.clientWidth ?? window.innerWidth;
  const motionDuration = (): number => (prefersReducedMotion() ? 0 : MOVE_MS);
  $effect(() => { if (preview || parked) { dragX = 0; exitDirection = 0; swiping = false; } if (!sidePanelOpen || parked || transforming) panelFull = false; });
  let settled = $state(false), slideReveal = $state(0);
  // `plain`: the terminal module failed to load, so the text fallback is all there will be.
  let renderReady = $state(false), promoting = $state(false), plain = $state(false), wasPreview = false;
  let stableKey = '', settleTimer: ReturnType<typeof setTimeout> | undefined;
  let resize = $state(false);
  const fitToPane = true, wrap = true;
  $effect(() => {
    settled = false; stableKey = ''; clearTimeout(settleTimer);
    if (wasPreview && !preview && fitToPane) promoting = true;
    wasPreview = preview; resize = fitToPane && !preview;
  });
  let snapshot = $state.raw<Snapshot | null>(null), view = $state.raw<SnapshotView | null>(null);
  let status = $state<StreamStatus>(''), visible = $state(!document.hidden), aligned = $state(false);
  let revealed = $state(false);
  let revealTimer: ReturnType<typeof setTimeout> | undefined, revealLimit: ReturnType<typeof setTimeout> | undefined;
  let composing = $state(false), compositionText = $state(''), control = $state(false);
  // IME text already sent whose echo has not come back yet, and the serial of the last painted frame.
  let unechoed = $state(''), painted = $state(0);
  let autoFocused = false;
  let paints = 0, echoTimer: ReturnType<typeof setTimeout> | undefined;
  let keyboard: ReturnType<typeof terminalInput> | null = null;
  const touch = isCoarsePointer();
  const virtualKeyboard = touch;
  let pasteSheet = $state(false);
  let message = $state(''), queued = $state(0), stopped = $state(false);
  let marks = $state.raw<readonly Mark[]>([]), copyNote = $state.raw<CopyNote | null>(null);
  const copier = new TerminalCopy({ screen: () => view, mark: (next) => { marks = next; }, note: (next) => { copyNote = next; }, wraps: () => screenWraps(url, pane) });
  let face = $state<HTMLDivElement>(), termCol = $state<HTMLDivElement>();
  const files = new KnownFiles(() => url, () => pane);
  const links: ScreenLinks = new ScreenLinks(files, {
    view: () => view, remote: () => remote, painted: () => painted, root: () => root, frame: () => termCol ?? face,
    open: (info, link) => { panel.show(info, link.url, link.line); },
  });
  const panel: FilePanel = new FilePanel(files, {
    url: () => url, pane: () => pane, session: () => session, mounted: () => mounted, front: () => mounted && !parked && !preview,
    covered: () => panelFull, textarea: () => textarea, leaving: () => { links.close(); onvkbflush?.(); },
    onfile: (file, replace) => { onfilechange?.(file, replace); }, ondrawer: (drawer) => { ondrawerchange?.(drawer); }, error: setMessage,
  });
  const fileDrawerOpen = $derived(!preview && routeDrawer !== null);
  const sidePanelOpen = $derived(wide && !preview && (panel.shown !== null || routeDrawer !== null));
  const hasSideContent = $derived((routeDrawer !== null && !preview && !panel.shown) || panel.shown !== null);
  let rightPct = $state(loadRightPct()), panelFull = $state(false); const setPanelFull = (full: boolean): void => { panelFull = full; };
  const notice = $derived(detailNotice(connectionNotice, host, queued, stopped ? `${message || 'An input was refused'} · tap the terminal to go on typing` : message));
  let box = $state<HTMLDivElement>(), root = $state<HTMLDivElement>(), canvas = $state<HTMLCanvasElement>(), textarea = $state<HTMLTextAreaElement>();
  let watcher: ScreenWatch | null = null, controller: ReturnType<typeof gestures> | null = null;
  // The canvas renderer keeps the device pixel ratio it was created with.
  let terminal: typeof import('./terminal') | null = null, viewRatio = 0;
  let generation = 0, lastPaint: PaintFrame | null = null, mounted = false, sizeTimer: ReturnType<typeof setTimeout> | undefined;
  let needsLayout = false, flushLayout: (() => void) | null = null;
  const plainText = $derived(snapshot?.text.replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, '') ?? '');
  const present = $derived(session !== null), enabled = $derived(online && present);
  const remote = $derived(!parked && !preview && !sliding && !swiping && !promoting && revealed && enabled && status === 'live' && aligned);
  function setMessage(text: string): void { message = text; }
  function stop(keepSize = false, keepPreview = false): void {
    // The keyboard types into the terminal in front, not into one kept behind it.
    if (!parked && !preview) onvkbflush?.();
    controller?.cancel(); clearTimeout(settleTimer); stableKey = ''; settled = false; clearTimeout(sizeTimer); clearTimeout(echoTimer); unechoed = ''; pasteSheet = false; links.stop(); if (!keepPreview) panel.close(false); clearTimeout(revealTimer); clearTimeout(revealLimit); revealTimer = undefined; watcher?.close(keepSize); watcher = null; keyboard?.cancel(); textarea?.blur(); status = ''; generation++;
  }
  function start(): void {
    stop(false, true);
    if (!mounted || !present || document.hidden) return;
    requestAnimationFrame(focusDesktop);
    if (!revealed) revealLimit = setTimeout(() => { if (mounted) revealed = true; }, 1800);
    const version = generation;
    const active = (): boolean => mounted && version === generation && !document.hidden;
    // A phone need not draw every step of an agent's spinner. After input the daemon is as quick as ever.
    watcher = watchScreen({ url, pane, pace: touch ? 150 : undefined,
      onScreen(r) { if (active()) { unechoed = awaitingEcho(unechoed, snapshot?.cursor, r.cursor); snapshot = r; } },
      // A recovered stream supersedes the errors left by the outage, except the
      // notice that explains why only plain text is shown.
      onStatus(s) { if (active()) { status = s; if (s === 'polling') promoting = false; else if (s === 'live') { if (!plain) setMessage(''); keyboard?.flush(); } } },
      onViewportError(error) { if (active()) { resize = false; promoting = false; updateStability(); setMessage(error); } },
      // A new stream gets a new viewer token; try the phone size again.
      onViewer() { if (active() && fitToPane && !preview) { if (!resize) setMessage(''); resize = true; } },
      onCopy(text) { if (active()) copier.receive(text); },
    });
    void import('./terminal').then((module) => {
      if (!active() || !box || !root || !canvas) return;
      terminal = module;
      if (!view) { view = module.createView(box, root, canvas, { fontSize: termFontSize, lineHeight: termLineHeight, focused: terminalFocused }); viewRatio = devicePixelRatio; }
      lastPaint = null; paint(); applyViewport();
    }).catch((e: unknown) => { if (active()) { plain = true; setMessage(`Ghostty: ${errorMessage(e)}`); } });
  }
  function ensureViewRatio(): void {
    // Another display or a browser zoom changed the pixel ratio: a renderer built
    // for the old one would stay blurry (or keep reallocating) until reopened.
    if (!terminal || !root || !canvas || !box || !view || viewRatio === devicePixelRatio) return;
    view.dispose();
    view = terminal.createView(box, root, canvas, { fontSize: termFontSize, lineHeight: termLineHeight, focused: terminalFocused });
    viewRatio = devicePixelRatio;
    lastPaint = null;
  }
  // Nothing is left on the canvas of a terminal that was behind another: rather an old size than none.
  let emptied = false;
  function awaitingResize(snap: Snapshot, currentView: SnapshotView): boolean {
    const desired = currentView.viewport();
    if (shouldWaitForResize({ resize, status, preview, revealed, promoting, snapW: snap.width, snapH: snap.height, cols: desired.cols, rows: desired.rows })) {
      aligned = false; updateStability();
      if (!revealed || promoting) applyViewport();
      return true;
    }
    if (resize && status !== 'polling' && !(preview && revealed && !promoting)) promoting = false;
    return false;
  }
  function paint(): void {
    if (!snapshot || !visible || !box || !view) return;
    ensureViewRatio();
    if (!emptied && awaitingResize(snapshot, view)) return;
    emptied = false;
    const fit = fitToPane || resize;
    const frame = buildPaintFrame(snapshot, { wrap, fit, fontSize: termFontSize, lineHeight: termLineHeight, cw: box.clientWidth, ch: box.clientHeight, dpr: devicePixelRatio });
    // The canvas already shows this frame. A frame at another size may have
    // cleared `aligned` in between (a resize that was undone, a reconnect).
    if (samePaintFrame(lastPaint, frame)) { aligned = view.isPhysical(); updateStability(); return; }
    try {
      view.render(snapshot, wrap, fit); lastPaint = frame; renderReady = true; promoting = false; painted = ++paints;
      if (preview) revealed = true;
      // Ghostty physical grid only; never guess coordinates on locally wrapped text.
      aligned = view.isPhysical();
      updateStability(); prepareReveal();
    } catch (e) { setMessage(errorMessage(e)); aligned = false; }
  }
  function updateStability(): void {
    if (!view || !snapshot || !box) return;
    const desired = view.viewport();
    const ready = preview ? snapshot.width === desired.cols && snapshot.height === desired.rows : isViewportSettled({ resize, status, snapW: snapshot.width, snapH: snapshot.height, cols: desired.cols, rows: desired.rows });
    const key = `${snapshot.width}|${snapshot.height}|${box.clientWidth}|${box.clientHeight}|${resize}|${status}`;
    if (!ready) { clearTimeout(settleTimer); stableKey = ''; settled = false; return; }
    if (stableKey === key) return;
    stableKey = key; settled = false; clearTimeout(settleTimer);
    settleTimer = setTimeout(() => { if (mounted) settled = true; }, 140);
  }
  $effect(() => { if (!enabled) settled = true; });
  $effect(() => {
    if (!sliding || !page) return;
    const node = page;
    let frame = 0, start: number | null = null;
    const step = (): void => {
      const time = performance.now();
      const rect = node.getBoundingClientRect(), viewport = node.parentElement?.getBoundingClientRect() ?? rect;
      const fraction = clippedFraction(rect.left,rect.right,viewport.left,viewport.right,node.clientWidth);
      if (renderReady || !enabled || plain) {
        start ??= time;
        const t = motionDuration() === 0 ? 1 : Math.min(1,(time-start)/300);
        slideReveal = 1 - (1-t)**3;
      }
      if (!preview && fraction >= .999 && slideReveal >= 1) { onarrived(); return; }
      frame = requestAnimationFrame(step);
    };
    slideReveal = 0; frame = requestAnimationFrame(step);
    return () => { cancelAnimationFrame(frame); };
  });
  $effect(() => {
    if (!preview && sliding) { clearTimeout(contextTimer); showContext = true; contextTimer = setTimeout(() => { showContext = false; }, 1000); }
  });
  function prepareReveal(): void {
    if (revealed || !view || !snapshot) return;
    const desired = view.viewport();
    if (!isViewportSettled({ resize, status, snapW: snapshot.width, snapH: snapshot.height, cols: desired.cols, rows: desired.rows })) { clearTimeout(revealTimer); revealTimer = undefined; return; }
    // Wait briefly for the resized TUI's first redraw, not for a pause in agent output.
    revealTimer ??= setTimeout(() => { if (mounted) revealed = true; }, 120);
  }
  function applyViewport(): void { if (!parked && visible && view) watcher?.setViewport(resize ? view.viewport() : null); }
  $effect(() => { if (parked && view) { view.release(); lastPaint = null; emptied = true; } });
  $effect(() => { if (!parked && view && snapshot && visible) paint(); });
  $effect(() => { if (!parked && view && visible && status === 'live') applyViewport(); });
  // A face that was stopped but stays mounted has no intro to restart it: the
  // pane left one poll and came back, parked in the warm pool, or rotated back mid-turn.
  $effect(() => {
    if (!present || parked) stop(true, true);
    else if (!preview) untrack(() => { if (mounted && !watcher && !document.hidden) start(); });
  });
  $effect(() => { if (!parked && needsLayout) { needsLayout = false; untrack(() => flushLayout?.()); } });
  $effect(() => { const size = termFontSize, line = termLineHeight; if (!view) return; if (parked) { needsLayout = true; return; } view.setTypography(size, line); paint(); clearTimeout(sizeTimer); sizeTimer = setTimeout(applyViewport, 100); });
  $effect(() => { if (!remote) controller?.cancel(); });
  $effect(() => { if (online || status === 'live') keyboard?.flush(); });
  function openFromChip(path: string, chip?: HTMLElement): void {
    void panel.openRecentFile(path, (change) => { growFile(page, chip, change); });
  }
  // Each change comes a moment later, when the reader may have closed it or gone on.
  function closeFile(): void {
    const path = panel.shown?.path;
    shrinkFile(page, path ?? '', () => { if (panel.shown?.path === path) panel.close(); });
  }
  function closeDrawer(): void {
    const route = routeDrawer;
    shrinkFile(page, route?.diff ?? '', () => { if (route && routeDrawer === route) ondrawerchange?.(null); });
  }
  function openFiles(): void {
    onvkbflush?.(); if (panel.shown && !panel.shown.path) panel.close(false); ondrawerchange?.(resumeRoute(url, pane));
  }
  $effect(() => {
    if (parked || preview) return;
    const target = routeFile; void panel.shown;
    untrack(() => { panel.follow(target, () => !preview && routeFile?.path === target?.path); });
  });
  // A file picked in the browser of files must not open once that is closed.
  $effect(() => { if (!routeDrawer) untrack(() => { panel.forget(); }); });
  $effect(() => {
    if (!parked && !preview && panel.editing && virtualKeyboard) onvkbopen?.();
  });
  /** The agent's log stands in for an empty terminal. It takes no input, save a key that is to stop it. */
  const logged = $derived(session?.headless === true && snapshot !== null && !plainText.trim());
  let typing = $state(false);
  $effect(() => { if (parked || !logged) typing = false; });
  const reading = $derived(!parked && !preview && ((logged && !typing && !panel.editing) || ((!wide || panelFull) && (panel.read || (!panel.shown && routeDrawer !== null)))));
  $effect(() => {
    if (!reading) return;
    onreading?.(true);
    return () => { onreading?.(false); };
  });
  $effect(() => { void painted; const live = remote; untrack(copier.refresh); links.repainted(live); });
  // Draw composing text at the terminal caret when focused and a caret is visible.
  const terminalFocused = $derived(!parked && !preview && (wide || !panel.shown) && (composing || (virtualKeyboard && vkbOpen)));
  function bindRightSplit(node: HTMLElement): { destroy: () => void } { return attachRightSplitHandle(node, (pct) => { rightPct = pct; }); }
  function resetRightSplit(): void { rightPct = DEFAULT_RIGHT_PCT; saveRightPct(null); }
  let preeditInline = $state(false);
  $effect(() => {
    view?.setFocused(terminalFocused);
  });
  $effect(() => {
    const sent = terminalFocused ? unechoed : '';
    const comp = terminalFocused ? compositionText : '';
    if (!view || (!sent && !comp)) { view?.preedit('', ''); preeditInline = false; return; }
    void painted; // the caret moves with each painted frame
    preeditInline = view.preedit(sent, comp);
  });
  /** On a phone a file or the file browser lies over the terminal: nobody types into what they cannot see. */
  const covered = (): boolean => !wide && (panel.shown !== null || fileDrawerOpen);
  function focusDesktop(): void {
    if (!wide || virtualKeyboard || parked || preview || !enabled || panel.shown || fileDrawerOpen || !mounted || !textarea) return;
    // Nor away from another field, such as the search among the links: what is typed there is not for the agent.
    if (hasOpenModal() || document.activeElement?.matches('input, textarea:not(#terminal-input), [contenteditable="true"]')) return;
    textarea.focus({ preventScroll: true });
  }
  // On desktop, automatically focus the terminal when opened so typing works immediately.
  $effect(() => {
    if (!wide || virtualKeyboard || parked || preview || !enabled || panel.shown || fileDrawerOpen) { autoFocused = false; return; }
    if (autoFocused || !textarea) return;
    autoFocused = true;
    requestAnimationFrame(focusDesktop);
  });
  function takeClip(clip: Clip): void {
    if (typeof clip === 'string') keyboard?.insert(clip);
    else void sendImage(clip);
  }
  /** Pastes the path of the image on the host, which agents attach as the image itself. */
  async function sendImage(image: Blob): Promise<void> {
    const to = { url, pane };
    setMessage('Sending the image…');
    try {
      // The space keeps what is typed next, or a second image, apart from the path.
      const text = (await uploadImage(to.url, image)) + ' ';
      // The reader may have moved on meanwhile; the image still belongs to this pane.
      if (mounted && watcher && keyboard) keyboard.insert(text);
      else await api(to.url, '/api/keys', { method: 'POST', headers, body: JSON.stringify({ pane: to.pane, text }) });
      if (mounted) setMessage('');
    } catch (e) {
      if (mounted) setMessage(`Image not sent: ${errorMessage(e)}`);
    }
  }
  async function pasteClipboard(fromSheet = false): Promise<void> {
    onvkbflush?.();
    try {
      const clip = await readClipboard();
      pasteSheet = false;
      takeClip(clip);
    } catch {
      if (fromSheet) setMessage('Tap the box and paste directly');
      else pasteSheet = true;
    }
  }
  function bindKeyboard(node: HTMLTextAreaElement): { destroy: () => void } {
    keyboard = terminalInput(node, {
      enabled: () => mounted && present && visible && !preview && watcher !== null,
      send, control: () => control || vkbControl, releaseControl: () => { control = false; onvkbcontrol?.(false); },
      focus: (focused) => { composing = focused; if (!focused) unechoed = ''; },
      image: (image) => { void sendImage(image); },
      onQueue: (count) => { queued = count; },
      onStop: (now) => { stopped = now; }, tooLong: () => { setMessage('Too long to paste (1 MB at most)'); },
      composition: (text, sent = '') => {
        compositionText = text;
        if (!sent) return;
        // Keep it on screen until its echo arrives; give up if nothing echoes it.
        unechoed += sent; clearTimeout(echoTimer); echoTimer = setTimeout(() => { unechoed = ''; }, 800);
      },
    });
    return { destroy() { keyboard?.destroy(); keyboard = null; } };
  }
  function leave(_node: HTMLElement): ReturnType<typeof fly> {
    // Browser history already animates the edge gesture. Only pane-to-pane
    // navigation needs an outro; a return to the list removes the face at once.
    if (preview || !exitDirection) return {duration:0};
    const width = pageWidth(), start = dragX, end = -exitDirection * width;
    return {duration:motionDuration(), easing:cubeEase, css:(t) => {
      const offset = end + (start-end)*t;
      return `transform:${cubeTransform(offset,width,motionDuration()===0)};opacity:${visibleFraction(offset,width)};--cube-shade:${1-visibleFraction(offset,width)}`;
    }};
  }
  function bindNavigation(node: HTMLElement): { destroy: () => void } {
    return terminalSwipe(node, {
      cancel: () => { controller?.cancel(); },
      isDragging: () => controller?.isDragging() ?? false,
      canNavigate: (direction) => direction < 0 ? canPrevious : canNext,
      preview: (offset, dragging) => {
        if (!mounted) return;
        dragX = Math.max(-pageWidth(), Math.min(pageWidth(), offset)); swiping = dragging;
        onswipe(dragX,pageWidth(),dragging);
        clearTimeout(contextTimer); showContext = true;
        if (!dragging) contextTimer = setTimeout(() => { showContext = false; }, 1000);
      },
      navigate: (direction) => { exitDirection = direction; swiping = false; onnavigate(direction); },
      back: () => { if (!wide) onback(); },
    });
  }
  function bindGestures(node: HTMLElement): { destroy: () => void } {
    controller = gestures(node, {
      rowHeight: () => view?.rowHeight() ?? 12, enabled: () => remote, snapshot: () => snapshot, cellAt: (x, y) => view?.cellAt(x, y) ?? null,
      // A gesture that went through supersedes the error an earlier one left on screen.
      send: async (gesture) => { if (!watcher) throw new Error('not connected'); await watcher.pointer(gesture); if (message) setMessage(''); },
      error: (error) => { setMessage(error); }, released: copier.released, select: copier,
      link: (cell, touch) => {
        // A path the host has just said is not a file is ordinary text.
        const link = view?.linkAt(cell, touch ? 1 : 0, (link) => link.kind === 'file' && files.known(link.url) === null) ?? null;
        if (!link) return null;
        // Source paths fill an agent's screen: a fingertip opens one by a long press,
        // and a tap on it still raises the keyboard.
        const hold = touch && link.source === true;
        return { hold, act: (x, modifier) => {
          if (hold) holdTouchSelection();
          if (link.kind === 'file') void links.openFile(link, x);
          // The modifier that opens a link in any terminal skips the menu.
          else if (modifier) window.open(link.url, '_blank', 'noopener,noreferrer');
          else links.openMenu(link, x);
        } };
      },
    });
    const unwatch = links.watch(node);
    return { destroy() { unwatch(); controller?.destroy(); controller = null; } };
  }
  /** Leaves the place it was scrolled back to, where keys mean something else. */
  async function followed(): Promise<boolean> {
    if (snapshot?.mode !== 'copy-mode' || !watcher) return true;
    const { width, height } = snapshot;
    try {
      await watcher.pointer({ action:'follow', x:0, y:0, delta:0, width, height });
      return true;
    } catch (e) {
      if (isViewerLost(e) || isTransientError(e)) return false;
      throw e;
    }
  }
  async function send(body: TerminalCommand, id: string): Promise<SendResult> {
    if (!present) return false;
    if (!online) return 'retry';
    if (mounted) copier.typed();
    try {
      if (!(await followed())) return 'retry';
      await postKeys(url, pane, id, body);
      if (mounted) { setMessage(''); watcher?.refresh(); } return true;
    } catch (e) {
      if (isTransientError(e)) return 'retry';
      if (mounted) setMessage(errorMessage(e));
      return false;
    }
  }
  onMount(() => {
    mounted = true;
    const unregisterClose = registerClose(url + '|' + pane, (keepSize = false) => { stop(keepSize, true); });
    const unregisterVkb = registerVkb?.(url + '|' + pane, {
      // Sent on purpose, from a composer that shows the words: not refused like a stray key.
      send: (value) => { const to = panel.editor ?? keyboard; to?.text(value, false); to?.key('Enter'); },
      text: (value, ime) => { if (panel.editor) { onvkbcontrol?.(false); typeWithoutAlt(panel.editor, value, ime); } else if (!covered()) keyboard?.text(value, ime); },
      key: (k) => { if (panel.editor) { onvkbcontrol?.(false); panel.editor.key(k); return undefined; } return covered() ? undefined : keyboard?.key(k); },
      compose: (text) => { if (panel.editor) panel.editor.compose(text); else if (!covered()) compositionText = text; },
      copy: () => { if (panel.editor) void panel.editor.copy(); else void panel.showScreenText(); },
      paste: () => { if (panel.editor) void panel.editor.paste(); else if (!covered()) void pasteClipboard(); },
      files: openFiles,
      focus: focusDesktop,
    });
    if (!parked) start();
    contextTimer = setTimeout(() => { showContext = false; }, 1000);
    const hide = (): void => { if (!preview && !parked) { dragX = 0; swiping = false; onswipe(0,pageWidth(),false); onvkbflush?.(); } visible = false; stop(false, true); };
    const show = (): void => { visible = !document.hidden; if (visible && !parked) start(); };
    const visibility = (): void => { if (document.hidden) hide(); else show(); };
    const pageshow = (e: PageTransitionEvent): void => { if (e.persisted) show(); };
    const onOnline = (): void => { keyboard?.flush(); };
    document.addEventListener('visibilitychange', visibility); window.addEventListener('pagehide', hide); window.addEventListener('pageshow', pageshow); window.addEventListener('online', onOnline);
    let layoutFrame = 0, lastBoxW = box?.clientWidth ?? 0, lastBoxH = box?.clientHeight ?? 0;
    const runLayout = (): void => {
      layoutFrame = 0;
      if (!mounted) return;
      if (parked) { needsLayout = true; return; }
      needsLayout = false;
      const w = box?.clientWidth ?? 0, h = box?.clientHeight ?? 0;
      const resized = w !== lastBoxW || h !== lastBoxH;
      lastBoxW = w; lastBoxH = h;
      paint();
      if (resized) { view?.draw(); clearTimeout(sizeTimer); sizeTimer = setTimeout(applyViewport, 100); }
    };
    const layoutChanged = (): void => { if (parked) { needsLayout = true; return; } if (!layoutFrame) layoutFrame = requestAnimationFrame(runLayout); };
    flushLayout = runLayout;
    // Keyboard geometry can change before WebKit delivers ResizeObserver.
    // App's viewport handler updates the shell first; measure that visible area.
    const viewport = window.visualViewport;
    viewport?.addEventListener('resize', layoutChanged);
    viewport?.addEventListener('scroll', layoutChanged);
    window.addEventListener('resize', layoutChanged);
    const observer = new ResizeObserver(layoutChanged); if (box) observer.observe(box);
    return () => {
      flushLayout = null; cancelAnimationFrame(layoutFrame); unregisterClose(); unregisterVkb?.(); clearTimeout(contextTimer); mounted = false; copier.dispose(); stop(true); viewport?.removeEventListener('resize', layoutChanged); viewport?.removeEventListener('scroll', layoutChanged); window.removeEventListener('resize', layoutChanged); view?.dispose(); view = null; observer.disconnect();
      document.removeEventListener('visibilitychange', visibility); window.removeEventListener('pagehide', hide); window.removeEventListener('pageshow', pageshow); window.removeEventListener('online', onOnline);
    };
  });
</script>

<section bind:this={page} onintrostart={() => { dragX = 0; exitDirection = 0; swiping = false; if (page) page.inert = preview || parked; if (mounted && !watcher && !parked) start(); }} onoutrostart={() => { if (page) page.inert = true; stop(true); }}
  in:fly={{ x: entryDirection ? entryDirection * pageWidth() : 16, duration: preview || parked || sliding || wide ? 0 : motionDuration(), opacity: entryDirection ? 1 : 0 }}
  out:leave
  style:transform={parked ? undefined : transforming ? cubeTransform(faceOffset, pageWidth(), motionDuration() === 0) : undefined}
  style:--cube-shade={parked ? 0 : 1-visibleFraction(faceOffset,pageWidth())}
  style:opacity={parked ? 0 : sliding && !clickRotating ? 1 : visibleFraction(faceOffset,pageWidth())}
  class:swiping={swiping || slideDragging} class:swipe-return={!swiping && !exitDirection && !slideDragging} class:parked
  inert={preview || parked} data-preview={preview} data-settled={settled} data-reveal={sliding ? slideReveal : 1}
  id="detail" class="open" class:composing aria-label="Agent terminal">
  {#if notice}<div class="connection-notice" role="status" aria-live="polite">{notice}</div>{/if}
  {#if showContext || swiping || sliding}<div class="terminal-context" style:transform="translateY(-50%)" transition:fade={{duration:swiping || sliding || clickRotating ? 0 : motionDuration()}} role="status"><strong>{host}:{session?.windowIndex ?? ''}.{session?.paneIndex ?? ''} <span class="agent-name {session?.agent ?? ''}">{session?.agent ?? ''}</span></strong><span>{base(session?.cwd ?? '')} {session?.branch ?? ''}</span></div>{/if}
  <div class="terminal-face-content" class:split-wide={sidePanelOpen} bind:this={face} style:opacity={sliding ? slideReveal : 1}>
  <div class="terminal-col" inert={panelFull && sidePanelOpen} bind:this={termCol}>
  <div class="sbar"></div>
  <div class="terminal-surface" class:remote class:on-link={links.hovered !== null} use:bindNavigation use:bindGestures>
  <div id="screen" bind:this={box} class:remote class:preparing={!revealed} aria-busy={!revealed}>
    <div id="term" bind:this={root} hidden={!view}><canvas bind:this={canvas} aria-hidden="true"></canvas>{#each (links.hovered && view?.linkBoxes(links.hovered)) || [] as box}<div class="link-underline" style:left={box.left + 'px'} style:top={box.top + 'px'} style:width={box.width + 'px'} style:height={box.height + 'px'}></div>{/each}{#each marks as mark}<div class="selected-text" style:left={mark.left + 'px'} style:top={mark.top + 'px'} style:width={mark.width + 'px'} style:height={mark.height + 'px'}></div>{/each}</div>
    {#if !view}<pre id="plain" style:white-space={wrap ? 'pre-wrap' : 'pre'}>{plainText}</pre>{/if}
  </div>
  {#if session && logged}<HeadlessLog {url} {pane} {session} active={!parked && !preview} onkeyboard={virtualKeyboard && !vkbOpen ? () => { typing = true; onvkbopen?.(); } : undefined} />{/if}
  <textarea id="terminal-input" aria-label="Terminal input" bind:this={textarea} use:bindKeyboard rows="1" inputmode={virtualKeyboard ? 'none' : undefined} enterkeyhint="enter" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck={false} disabled={!enabled || preview} onclick={() => { if (virtualKeyboard && !vkbOpen && enabled && !preview) onvkbopen?.(); }}></textarea>
  {#if terminalFocused && compositionText && !preeditInline}
    <div class="ime-fallback" aria-hidden="true"><span>{compositionText}</span></div>
  {/if}
  </div>
  {#if session && !preview}
    <RecentLinksRail {parked} links={session.recentLinks} scopeKey={`${host}|${session.cwd || pane}`} aboveVkb={vkbOpen} onfiles={openFiles} onopenfile={openFromChip} oninserttext={(text) => { onvkbflush?.(); keyboard?.text(text); textarea?.focus({ preventScroll: true }); }} />
  {/if}
  {#if !virtualKeyboard}
    <DetailToolbar {enabled} {preview} copyMode={snapshot?.mode === 'copy-mode'} live={status === 'live'} {control} {textarea} shifted={() => keyboard?.shifted() ?? false} {onback} onfollow={() => { controller?.follow(); }} ontext={() => { void panel.showScreenText(); }} onpaste={() => { void pasteClipboard(); }} ontogglecontrol={() => { control = !control; }} onkey={(k) => keyboard?.key(k) ?? Promise.resolve(false)} {onvkbflush} />
  {/if}
  <DetailOverlays linkMenu={links.menu} {copyNote} oncopy={copier.accept} {pasteSheet} oncloselinkmenu={links.close} onclosepaste={() => { pasteSheet = false; }} onpasteclipboard={() => { void pasteClipboard(true); }} onpasted={takeClip} />
  </div>
  {#if sidePanelOpen}<button type="button" class="right-split-handle" aria-label="Resize side panel" title="Drag to resize, double-click to reset" use:bindRightSplit ondblclick={resetRightSplit}></button>{/if}
  {#if hasSideContent}
    <aside data-theme="app" class="side-panel" class:overlay={!wide} class:full={panelFull && sidePanelOpen} style:--right-w={wide ? `${rightPct}%` : undefined}>
      {#if routeDrawer && !preview && !panel.shown}<FileDrawer full={panelFull} onfull={wide ? setPanelFull : undefined} {url} {pane} cwd={session?.cwd ?? ''} route={routeDrawer} {vkbOpen} onroute={(next, replace) => { ondrawerchange?.(next, replace); }} onopenfile={panel.openProjectFile} onclose={closeDrawer} />{/if}
      {#if panel.shown}<Preview full={panelFull} onfull={wide ? setPanelFull : undefined} shown={panel.shown} hostUrl={url} {pane} cwd={session?.cwd ?? ''} active={!parked && !preview} {vkbOpen} initialPreview={panel.preview} onclose={closeFile} onbrowse={panel.browse} onsave={panel.save} onreload={panel.reload} onopenfile={panel.openProjectFile} oneditor={(h) => { panel.editor = h; }} oneditmode={(active) => { panel.editing = active; }} onpreviewchange={panel.previewChanged} {onvkbopen} onrefocus={() => { textarea?.focus({ preventScroll: true }); }} />{/if}
    </aside>
  {/if}
  </div>
</section>
