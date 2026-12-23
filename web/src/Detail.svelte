<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { visibleFraction, cubeTransform, cubeEase, clippedFraction, MOVE_MS } from './swipe-motion';
  import { terminalSwipe } from './terminal-swipe';
  import { watchScreen, type ScreenWatch } from './live-screen';
  import { api, errorMessage, headers, isTransientError, parseSnapshot, type Session, type Snapshot, type StreamStatus } from './protocol';
  import { base } from './format';
  import { gestures } from './gestures';
  import DetailOverlays, { type LinkMenu } from './DetailOverlays.svelte';
  import DetailToolbar from './DetailToolbar.svelte';
  import RecentLinksRail from './RecentLinksRail.svelte';
  import { terminalInput, type SendResult, type TerminalCommand } from './terminal-input';
  import { awaitingEcho } from './ansi';
  import { sameLink, type Link } from './links';
  import { baseName, fileQuery, fileSize, opensInTab, parseFileInfo, shownType, viewOf, viewUrl, type FileInfo, type SaveResult, type Shown } from './files';
  import Preview from './Preview.svelte';
  import FileDrawer from './FileDrawer.svelte';
  import type { EditorHandle } from './cm-editor';
  import type { DrawerRoute, FileRoute } from './route';
  import type { SnapshotView } from './terminal';
  import { TerminalCopy, type CopyNote, type Mark } from './terminal-copy';
  import { buildPaintFrame, computeLinkMenuPosition, detailNotice, fetchFileText, findGitDiffPath, holdTouchSelection, httpFileError, isViewportSettled, postFileSave, samePaintFrame, shouldWaitForResize, type PaintFrame } from './detail-logic';
  import { attachRightSplitHandle, DEFAULT_RIGHT_PCT, loadRightPct, saveRightPct } from './split-pane';
  import { hasOpenModal, isCoarsePointer, prefersReducedMotion } from './dom-guards';
  export interface VkbHandler { text: (value: string, ime?: boolean) => void; key: (k: string) => void; compose: (text: string) => void; copy: () => void; paste: () => void; files: () => void }
  interface Props { rotationOffset?:number|undefined; connectionNotice: string; preview: boolean; parked?: boolean; sliding: boolean; slideOffset: number; slideDragging: boolean; onswipe: (offset:number,width:number,dragging:boolean) => void; onarrived: () => void; entryDirection: -1 | 0 | 1; canPrevious: boolean; canNext: boolean; url: string; host: string; pane: string; session: Session | null; online: boolean; wide: boolean; onback: () => void; onnavigate: (direction: -1 | 1) => void; registerClose: (key: string, close: (keepSize?: boolean) => void) => () => void; vkbOpen?: boolean; vkbControl?: boolean; onvkbcontrol?: (next: boolean) => void; onvkbopen?: () => void; onvkbsuppress?: (suppressed: boolean) => void; onvkbflush?: () => void; registerVkb?: (key: string, handler: VkbHandler) => () => void; termFontSize?: number; termLineHeight?: number; routeFile?: FileRoute | null; routeDrawer?: DrawerRoute | null; onfilechange?: (file: FileRoute | null, replace?: boolean) => void; ondrawerchange?: (drawer: DrawerRoute | null, replace?: boolean) => void }
  let { rotationOffset, connectionNotice, preview, parked = false, sliding, slideOffset, slideDragging, onswipe, onarrived, entryDirection, canPrevious, canNext, url, host, pane, session, online, wide, onback, onnavigate, registerClose, vkbOpen = false, vkbControl = false, onvkbcontrol, onvkbopen, onvkbsuppress, onvkbflush, registerVkb, termFontSize = 12, termLineHeight = 1, routeFile = null, routeDrawer = null, onfilechange, ondrawerchange }: Props = $props();
  // Fit the active real PTY to the available surface using native font metrics and adaptive columns.
  let showContext = $state(true), dragX = $state(0), swiping = $state(false);
  const faceOffset=$derived(rotationOffset??(sliding?slideOffset:dragX));
  const clickRotating=$derived(rotationOffset!==undefined);
  const transforming = $derived(faceOffset !== 0 || swiping || sliding || clickRotating);
  let exitDirection = $state<-1 | 0 | 1>(0), page = $state<HTMLElement>();
  let contextTimer: ReturnType<typeof setTimeout> | undefined;
  const pageWidth = (): number => page?.clientWidth ?? window.innerWidth;
  const motionDuration = (): number => (prefersReducedMotion() ? 0 : MOVE_MS);
  $effect(() => { if (preview) { dragX = 0; exitDirection = 0; swiping = false; } if (!sidePanelOpen || parked || transforming) panelFull = false; });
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
  let message = $state(''), queued = $state(0);
  // Web links on the screen: the one under the mouse is underlined; a click or tap
  // on one offers to open or copy it instead of reaching the pane.
  // `note`: for a file path, what became of asking the host about it.
  let hovered = $state.raw<Link | null>(null), linkMenu = $state.raw<LinkMenu | null>(null), marks = $state.raw<readonly Mark[]>([]), copyNote = $state.raw<CopyNote | null>(null);
  const copier = new TerminalCopy({ screen: () => view, mark: (next) => { marks = next; }, note: (next) => { copyNote = next; } });
  let mouse: { x: number; y: number } | null = null, face = $state<HTMLDivElement>(), termCol = $state<HTMLDivElement>(), linkTimer: ReturnType<typeof setTimeout> | undefined;
  // Paths of images and documents on the screen open a preview, if the file exists
  // on the host. The host is asked about one path, only when the pointer rests on
  // it or it is pressed; the answer is remembered briefly.
  const FOUND_FOR = 30_000, MISSING_FOR = 10_000;
  const files = new Map<string, { info: FileInfo | null; at: number }>(), asking = new Map<string, Promise<FileInfo | null>>();
  let askTimer: ReturnType<typeof setTimeout> | undefined, askingAbout = '';
  // `refocus`: the terminal had the keyboard when the panel opened, and gets it back.
  let filePreview = $state.raw<Shown | null>(null), loading: AbortController | null = null, refocus = false;
  let editorHandle: EditorHandle | null = null, previewEditing = $state(false);
  const fileDrawerOpen = $derived(!preview && routeDrawer !== null);
  const sidePanelOpen = $derived(wide && !preview && (filePreview !== null || routeDrawer !== null));
  const hasSideContent = $derived((routeDrawer !== null && !preview && !filePreview) || filePreview !== null);
  let rightPct = $state(loadRightPct()), panelFull = $state(false); const setPanelFull = (full: boolean): void => { panelFull = full; };
  let initialFilePreview = $state<boolean | undefined>(undefined), syncedRoutePath = '';
  const notice = $derived(detailNotice(connectionNotice, host, queued, message));
  let box = $state<HTMLDivElement>(), root = $state<HTMLDivElement>(), canvas = $state<HTMLCanvasElement>(), textarea = $state<HTMLTextAreaElement>();
  let watcher: ScreenWatch | null = null, controller: ReturnType<typeof gestures> | null = null;
  // The canvas renderer keeps the device pixel ratio it was created with.
  let terminal: typeof import('./terminal') | null = null, viewRatio = 0;
  let generation = 0, lastPaint: PaintFrame | null = null, mounted = false, sizeTimer: ReturnType<typeof setTimeout> | undefined;
  let needsLayout = false, flushLayout: (() => void) | null = null;
  const present = $derived(session !== null), enabled = $derived(online && present);
  const remote = $derived(!parked && !preview && !sliding && !swiping && !promoting && revealed && enabled && status === 'live' && aligned);
  function setMessage(text: string): void { message = text; }
  function stop(keepSize = false, keepPreview = false): void {
    onvkbflush?.();
    controller?.cancel(); clearTimeout(settleTimer); stableKey = ''; settled = false; clearTimeout(sizeTimer); clearTimeout(echoTimer); unechoed = ''; pasteSheet = false; closeLinkMenu(); if (!keepPreview) closeFilePreview(false); clearTimeout(askTimer); askingAbout = ''; clearTimeout(revealTimer); clearTimeout(revealLimit); revealTimer = undefined; watcher?.close(keepSize); watcher = null; keyboard?.cancel(); textarea?.blur(); status = ''; generation++;
  }
  function start(): void {
    stop(false, true);
    if (!mounted || !present || document.hidden) return;
    requestAnimationFrame(focusDesktop);
    if (!revealed) revealLimit = setTimeout(() => { if (mounted) revealed = true; }, 1800);
    const version = generation;
    const active = (): boolean => mounted && version === generation && !document.hidden;
    watcher = watchScreen({ url, pane,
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
    if (awaitingResize(snapshot, view)) return;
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
  /** What is known about a path: its file, `null` for none, `undefined` if the host has not been asked lately. */
  function fileKnown(path: string): FileInfo | null | undefined {
    const known = files.get(path);
    return known && Date.now() - known.at < (known.info ? FOUND_FOR : MISSING_FOR) ? known.info : undefined;
  }
  function askFile(path: string): Promise<FileInfo | null> {
    let request = asking.get(path);
    if (!request) {
      // A host that cannot answer (unreachable, or an older daemon) is not asked
      // again at once either: for now the path is not a link.
      request = api(url, fileQuery(pane, path, true)).then(parseFileInfo).catch((e: unknown) => { files.set(path, { info: null, at: Date.now() }); throw e; })
        .then((info) => { files.set(path, { info, at: Date.now() }); return info; }).finally(() => { asking.delete(path); });
      asking.set(path, request);
    }
    return request;
  }
  let hoverFrame = 0, lastHoverCell = '', lastHoverPainted = -1;
  function probeFileLink(path: string): void {
    if (fileKnown(path) !== undefined || askingAbout === path) return;
    clearTimeout(askTimer); askingAbout = path;
    // Not for every path the pointer crosses: only one it rests on.
    askTimer = setTimeout(() => { void askFile(path).catch(() => null).then(() => { askingAbout = ''; lastHoverPainted = -1; updateHover(); }); }, 120);
  }
  function updateHover(): void {
    const cell = remote && mouse && view ? view.cellAt(mouse.x, mouse.y) : null;
    const cellKey = cell ? `${cell.x},${cell.y}` : '';
    if (cellKey === lastHoverCell && painted === lastHoverPainted) return;
    lastHoverCell = cellKey;
    lastHoverPainted = painted;
    let next = cell && view ? view.linkAt(cell) : null;
    // A path is a link only once the host has said the file is there.
    if (next?.kind === 'file' && !fileKnown(next.url)) { probeFileLink(next.url); next = null; }
    else if (!next || next.kind === 'web') { clearTimeout(askTimer); askingAbout = ''; }
    if (!sameLink(hovered, next)) hovered = next;
  }
  function scheduleHover(): void {
    if (hoverFrame) return;
    hoverFrame = requestAnimationFrame(() => { hoverFrame = 0; updateHover(); });
  }
  function hover(e: PointerEvent | null): void {
    mouse = e?.pointerType === 'mouse' ? { x: e.clientX, y: e.clientY } : null;
    if (!mouse) { cancelAnimationFrame(hoverFrame); hoverFrame = 0; updateHover(); }
    else scheduleHover();
  }
  function closeLinkMenu(): void { clearTimeout(linkTimer); linkMenu = null; }
  function openLinkMenu(link: Link, x: number, note = ''): void {
    const boxes = view?.linkBoxes(link), origin = root?.getBoundingClientRect(), frame = (termCol ?? face)?.getBoundingClientRect();
    if (!boxes || !origin || !frame) return;
    const pos = computeLinkMenuPosition(boxes, origin.top, frame, x);
    if (!pos) return;
    clearTimeout(linkTimer);
    linkMenu = { link, ...pos, note };
  }
  /** A press on a path: the preview, at once if the file is known to be there. */
  async function openFile(link: Link, x: number): Promise<void> {
    const known = fileKnown(link.url);
    if (known) { showFile(known, link.url, link.line); return; }
    openLinkMenu(link, x, 'Checking…');
    const asked = linkMenu;
    let info: FileInfo | null = null, note = 'File not found';
    try { info = await askFile(link.url); } catch (e) { note = errorMessage(e); }
    if (linkMenu !== asked || !asked) return; // dismissed, or another link pressed, meanwhile
    if (info) { closeLinkMenu(); showFile(info, link.url, link.line); return; }
    linkMenu = { ...asked, note };
    clearTimeout(linkTimer); linkTimer = setTimeout(() => { if (linkMenu?.link === asked.link) closeLinkMenu(); }, 1800);
    updateHover();
  }
  function closeFilePreview(notify = true): void {
    const shown = filePreview; if (!shown) return;
    loading?.abort(); loading = null; editorHandle = null; previewEditing = false; syncedRoutePath = '';
    if (shown.src) URL.revokeObjectURL(shown.src); filePreview = null;
    if (notify && shown.path) onfilechange?.(null);
    const focusBack = (): void => { if (refocus && mounted && !preview) textarea?.focus({ preventScroll: true }); }; if (!panelFull) { focusBack(); return; }
    // Covered, the terminal is inert until the panel is gone. Let go of the editor before it is removed.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur(); void tick().then(focusBack);
  }
  async function saveFile(path: string, content: string, expectedEtag?: string, force = false): Promise<SaveResult> {
    const { result, size } = await postFileSave(url, { pane, path, content, expectedEtag, force });
    if (result.ok && filePreview?.path === path) filePreview = { ...filePreview, text: content, etag: result.etag, detail: fileSize(size ?? 0) };
    return result;
  }
  async function reloadFile(path: string): Promise<{ text: string; etag: string }> {
    const { text, etag, bytes } = await fetchFileText(url, pane, path);
    if (filePreview?.path === path) filePreview = { ...filePreview, text, etag, detail: fileSize(bytes) };
    return { text, etag };
  }
  /** Opens the panel in place of whatever it showed. Keys belong to it while it is open, not to the agent behind it. */
  function openPanel(shown: Shown): Shown {
    closeLinkMenu(); closeFilePreview(false);
    onvkbflush?.();
    refocus = document.activeElement === textarea; if (refocus) textarea?.blur();
    return filePreview = shown;
  }
  function fileError(statusCode: number, written: string): Error {
    if (statusCode === 404) files.set(written, { info: null, at: Date.now() });
    return new Error(httpFileError(statusCode));
  }
  async function loadFilePreview(info: FileInfo, written: string, opened: Shown, request: AbortController): Promise<void> {
    const timeout = setTimeout(() => { request.abort(); }, 30_000);
    try {
      const response = await fetch(url + fileQuery(pane, info.path), { signal: request.signal });
      if (!response.ok) throw fileError(response.status, written);
      const bytes = await response.arrayBuffer(), blob = new Blob([bytes], { type: shownType(info) });
      const text = info.kind === 'text' ? new TextDecoder().decode(bytes) : '';
      const etag = response.headers.get('ETag') ?? '';
      if (filePreview !== opened) return;
      filePreview = { ...opened, status: 'ready', src: URL.createObjectURL(blob), blob, text, etag };
    } catch (e) {
      if (filePreview === opened) filePreview = { ...opened, status: 'failed', note: request.signal.aborted ? 'Timed out' : errorMessage(e) };
    } finally { clearTimeout(timeout); if (loading === request) loading = null; }
  }
  /** `written`: the path as the terminal has it, which the answer was remembered under. */
  function showFile(info: FileInfo, written: string, line = 0, startPreview?: boolean): void {
    const view = viewOf(info);
    initialFilePreview = startPreview ?? (view === 'html' ? true : undefined);
    syncedRoutePath = info.path;
    const opened = openPanel({ title: baseName(info.path), detail: fileSize(info.size), path: info.path, mime: info.mime, view, status: 'loading', note: '',
      src: '', tabUrl: view === 'html' ? viewUrl(url, pane, info.path, info.viewToken) : '', blob: null, text: '', line, tab: opensInTab(info), bottom: false });
    onfilechange?.({ path: info.path, line, preview: initialFilePreview ?? false });
    if (!info.previewable) { filePreview = { ...opened, status: 'failed', note: `Too large to preview (${fileSize(info.size)})` }; return; }
    const request = new AbortController(); loading = request;
    void loadFilePreview(info, written, opened, request);
  }
  /** The terminal's recent text as text, to select and copy: the canvas has none.
   *  Wrapped lines come joined, as they were written. */
  function showScreenText(): void {
    const opened = openPanel({ title: 'Terminal text', detail: '', path: '', view: 'text', status: 'loading', note: '', src: '', blob: null, text: '', line: 0, tab: false, bottom: true });
    void api(url, `/api/screen?pane=${encodeURIComponent(pane)}&lines=2000`).then((answer) => {
      const text = parseSnapshot(answer).text.replace(/\s+$/, '');
      if (filePreview === opened) filePreview = { ...opened, status: 'ready', text, detail: `${text ? text.split('\n').length : 0} lines` };
    }).catch((e: unknown) => { if (filePreview === opened) filePreview = { ...opened, status: 'failed', note: errorMessage(e) }; });
  }
  let openFileSeq = 0;
  /** Resolves `false` when the host has no such file to show. */
  function openProjectFile(absPath: string, startPreview?: boolean, line = 0): Promise<boolean> {
    const seq = ++openFileSeq;
    return askFile(absPath).then((info) => {
      if (seq === openFileSeq && mounted && !parked && !preview && info) showFile(info, absPath, line, startPreview);
      return info !== null;
    }).catch((e: unknown) => { if (seq === openFileSeq && mounted) setMessage(errorMessage(e)); return true; });
  }
  function openRecentFile(path: string): void {
    if (!session?.branch) { void openProjectFile(path); return; }
    const seq = ++openFileSeq;
    void findGitDiffPath(url, pane, path, session.task?.started_at).then((found) => {
      if (seq !== openFileSeq || !mounted || parked || preview) return;
      if (found) { closeFilePreview(false); ondrawerchange?.({ tab: 'changes', dir: '', diff: found.path, ...(found.since ? { since: found.since } : {}) }); }
      else void openProjectFile(path);
    });
  }
  $effect(() => {
    if (parked || preview) return;
    const target = routeFile;
    if (!target) {
      if (filePreview?.path) untrack(() => closeFilePreview(false));
      return;
    }
    if (filePreview?.path === target.path || syncedRoutePath === target.path) return;
    syncedRoutePath = target.path;
    void askFile(target.path).then((info) => {
      if (preview || routeFile?.path !== target.path) return;
      if (info) showFile(info, target.path, target.line, target.preview);
      else { syncedRoutePath = ''; onfilechange?.(null); }
    }).catch(() => {
      if (syncedRoutePath === target.path) syncedRoutePath = '';
    });
  });
  $effect(() => {
    if (!parked && !preview) onvkbsuppress?.(pasteSheet);
  });
  $effect(() => {
    if (!parked && !preview && previewEditing && virtualKeyboard) onvkbopen?.();
  });
  // Each frame can move, change or remove what the pointer and the menu refer to.
  $effect(() => {
    void painted; void remote; untrack(copier.refresh);
    const shown = untrack(() => linkMenu);
    if (!mouse && !shown) return;
    scheduleHover();
    if (shown && !(remote && view?.links().some((link) => sameLink(link, shown.link)))) closeLinkMenu();
  });
  // Draw composing text at the terminal caret when focused and a caret is visible.
  const terminalFocused = $derived(!parked && !preview && (wide || !filePreview) && (composing || (virtualKeyboard && vkbOpen)));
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
  function focusDesktop(): void {
    if (!wide || virtualKeyboard || parked || preview || !enabled || filePreview || fileDrawerOpen || !mounted || !textarea) return;
    if (hasOpenModal()) return;
    textarea.focus({ preventScroll: true });
  }
  // On desktop, automatically focus the terminal when opened so typing works immediately.
  $effect(() => {
    if (!wide || virtualKeyboard || parked || preview || !enabled || filePreview) { autoFocused = false; return; }
    if (autoFocused || !textarea) return;
    autoFocused = true;
    requestAnimationFrame(focusDesktop);
  });
  async function pasteClipboard(fromSheet = false): Promise<void> {
    onvkbflush?.();
    try {
      const value = await navigator.clipboard.readText();
      pasteSheet = false;
      if (value) keyboard?.text(value);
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
      onQueue: (count) => { queued = count; },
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
        const link = view?.linkAt(cell, touch ? 1 : 0, (link) => link.kind === 'file' && fileKnown(link.url) === null) ?? null;
        if (!link) return null;
        // Source paths fill an agent's screen: a fingertip opens one by a long press,
        // and a tap on it still raises the keyboard.
        const hold = touch && link.source === true;
        return { hold, act: (x, modifier) => {
          if (hold) holdTouchSelection();
          if (link.kind === 'file') void openFile(link, x);
          // The modifier that opens a link in any terminal skips the menu.
          else if (modifier) window.open(link.url, '_blank', 'noopener,noreferrer');
          else openLinkMenu(link, x);
        } };
      },
    });
    const leave = (): void => { hover(null); };
    node.addEventListener('pointermove', hover); node.addEventListener('pointerleave', leave);
    return { destroy() { cancelAnimationFrame(hoverFrame); hoverFrame = 0; controller?.destroy(); controller = null; node.removeEventListener('pointermove', hover); node.removeEventListener('pointerleave', leave); } };
  }
  async function send(body: TerminalCommand, id: string): Promise<SendResult> {
    if (!present) return false;
    if (!online) return 'retry';
    copier.typed();
    try {
      if (snapshot?.mode === 'copy-mode' && watcher) {
        await watcher.pointer({ action:'follow', x:0, y:0, delta:0, width:snapshot.width, height:snapshot.height });
      }
      await api(url, '/api/keys', { method: 'POST', headers, body: JSON.stringify({ pane, id, ...body }) });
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
      text: (value, ime) => { if (editorHandle) { onvkbcontrol?.(false); editorHandle.text(value, ime); } else keyboard?.text(value, ime); },
      key: (k) => { if (editorHandle) { onvkbcontrol?.(false); editorHandle.key(k); } else void keyboard?.key(k); },
      compose: (text) => { if (editorHandle) editorHandle.compose(text); else compositionText = text; },
      copy: () => { if (editorHandle) void editorHandle.copy(); else showScreenText(); },
      paste: () => { if (editorHandle) void editorHandle.paste(); else void pasteClipboard(); },
      files: () => { onvkbflush?.(); ondrawerchange?.({ tab: 'changes', dir: '', diff: '' }); },
    });
    if (!parked) start();
    contextTimer = setTimeout(() => { showContext = false; }, 1000);
    const hide = (): void => { if (!preview && !parked) { dragX = 0; swiping = false; onswipe(0,pageWidth(),false); } visible = false; stop(false, true); };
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
  <div class="terminal-surface" class:remote class:on-link={hovered !== null} use:bindNavigation use:bindGestures>
  <div id="screen" bind:this={box} class:remote class:preparing={!revealed} aria-busy={!revealed}>
    <div id="term" bind:this={root} hidden={!view}><canvas bind:this={canvas} aria-hidden="true"></canvas>{#each (hovered && view?.linkBoxes(hovered)) || [] as box}<div class="link-underline" style:left={box.left + 'px'} style:top={box.top + 'px'} style:width={box.width + 'px'} style:height={box.height + 'px'}></div>{/each}{#each marks as mark}<div class="selected-text" style:left={mark.left + 'px'} style:top={mark.top + 'px'} style:width={mark.width + 'px'} style:height={mark.height + 'px'}></div>{/each}</div>
    {#if !view}<pre id="plain" style:white-space={wrap ? 'pre-wrap' : 'pre'}>{snapshot?.text.replace(/\x1b\[[0-?]*[ -\/]*[@-~]/g, '') ?? ''}</pre>{/if}
  </div>
  <textarea id="terminal-input" aria-label="Terminal input" bind:this={textarea} use:bindKeyboard rows="1" inputmode={virtualKeyboard ? 'none' : undefined} enterkeyhint="enter" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck={false} disabled={!enabled || preview} onclick={() => { if (virtualKeyboard && !vkbOpen && enabled && !preview) onvkbopen?.(); }}></textarea>
  {#if terminalFocused && compositionText && !preeditInline}
    <div class="ime-fallback" aria-hidden="true"><span>{compositionText}</span></div>
  {/if}
  </div>
  {#if session && !preview}
    <RecentLinksRail links={session.recentLinks} scopeKey={`${host}|${session.cwd || pane}`} aboveVkb={vkbOpen} onopenfile={openRecentFile} oninserttext={(text) => { onvkbflush?.(); keyboard?.text(text); textarea?.focus({ preventScroll: true }); }} />
  {/if}
  {#if !virtualKeyboard}
    <DetailToolbar {enabled} {preview} copyMode={snapshot?.mode === 'copy-mode'} live={status === 'live'} {control} {textarea} shifted={() => keyboard?.shifted() ?? false} {onback} onfollow={() => { controller?.follow(); }} ontext={showScreenText} onpaste={() => { void pasteClipboard(); }} ontogglecontrol={() => { control = !control; }} onkey={(k) => keyboard?.key(k) ?? Promise.resolve(false)} {onvkbflush} />
  {/if}
  <DetailOverlays {linkMenu} {copyNote} oncopy={copier.accept} {pasteSheet} showActions={remote && (wide || (!filePreview && !fileDrawerOpen))} oncloselinkmenu={closeLinkMenu} onclosepaste={() => { pasteSheet = false; }} onpasteclipboard={() => { void pasteClipboard(true); }} onpastetext={(value) => { keyboard?.text(value); }} onfiles={() => { if (filePreview && !filePreview.path) closeFilePreview(false); ondrawerchange?.({ tab: 'changes', dir: '', diff: '' }); }} />
  </div>
  {#if sidePanelOpen}<button type="button" class="right-split-handle" aria-label="Resize side panel" title="Drag to resize, double-click to reset" use:bindRightSplit ondblclick={resetRightSplit}></button>{/if}
  {#if hasSideContent}
    <aside data-theme="app" class="side-panel" class:overlay={!wide} class:full={panelFull && sidePanelOpen} style:--right-w={wide ? `${rightPct}%` : undefined}>
      {#if routeDrawer && !preview && !filePreview}<FileDrawer full={panelFull} onfull={wide ? setPanelFull : undefined} {url} {pane} route={routeDrawer} {vkbOpen} onroute={(next, replace) => { ondrawerchange?.(next, replace); }} onopenfile={openProjectFile} onclose={() => { ondrawerchange?.(null); }} />{/if}
      {#if filePreview}<Preview full={panelFull} onfull={wide ? setPanelFull : undefined} shown={filePreview} hostUrl={url} {pane} cwd={session?.cwd ?? ''} active={!parked && !preview} {vkbOpen} initialPreview={initialFilePreview} onclose={() => { closeFilePreview(); }} onsave={saveFile} onreload={reloadFile} onopenfile={openProjectFile} oneditor={(h) => { editorHandle = h; }} oneditmode={(active) => { previewEditing = active; }} onpreviewchange={(p) => { initialFilePreview = p; if (filePreview?.path) onfilechange?.({ path: filePreview.path, line: filePreview.line, preview: p }, true); }} {onvkbopen} onrefocus={() => { textarea?.focus({ preventScroll: true }); }} />{/if}
    </aside>
  {/if}
  </div>
</section>
