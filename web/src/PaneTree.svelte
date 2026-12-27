<script lang="ts">
  import { tick, onDestroy, onMount, untrack, type Snippet } from 'svelte';
  import { cubicOut } from 'svelte/easing';
  import type { TransitionConfig } from 'svelte/transition';
  import { missesMail, type Held, type Peer, type Session } from './protocol';
  import { agentLine, base, mailNote, requestLine, rowName, rowPlace, taskTime } from './format';
  import AgentIcon from './AgentIcon.svelte';
  import FlipLine from './FlipLine.svelte';
  import { MOVE_MS } from './swipe-motion';
  import SwipeRow from './SwipeRow.svelte';
  import SchematicOverlay from './SchematicOverlay.svelte';
  import DragOverlay from './DragOverlay.svelte';
  import RailPeekOverlay, { type RailPeek } from './RailPeekOverlay.svelte';
  import { groupMachines, groupProjects, type Grouping } from './tree-order';
  import { pickDrop, simulateLayout, type Box, type DropMode, type DropRow, type DropTarget, type LayoutWindow, type PanePlace } from './pane-drop';
  import { prefersReducedMotion } from './dom-guards';
  interface Row { h: Peer; s: Session; live: boolean }
  interface Props {
    machineStats?: Snippet<[Peer]>; machineStatus?: Snippet<[Peer]>; rows: Row[]; peers: Peer[]; knownHosts: ReadonlySet<string>; onlineHosts: ReadonlySet<string>; now: number; codexAccounts?: Readonly<Record<string,number>>; selected: string; busy: boolean; rail?: boolean; grouping?: Grouping; held?: Held[];
    onopen: (host: Peer, pane: string) => void;
    oncreate: (host: Peer, kind: 'window' | 'pane', basis: Session | null) => void;
    onmove: (host: Peer, source: string, target: string, mode: DropMode) => Promise<boolean>;
  }
  let { machineStats, machineStatus, rows, peers, knownHosts, onlineHosts, now, codexAccounts = {}, selected, busy, rail = false, grouping = 'machine', held = [], onopen, onmove, oncreate }: Props = $props();
  let revealed = $state<string | null>(null);
  function create(host: Peer, kind: 'window' | 'pane', basis: Session | null): void { revealed = null; oncreate(host, kind, basis); }
  let frozenRows = $state<Row[] | null>(null);
  const byProject = $derived(grouping === 'project');
  const groups = $derived(byProject ? groupProjects(peers, rows, held) : groupMachines(peers, frozenRows ?? rows));
  let source = $state<Row | null>(null), phase = $state<'idle' | 'armed' | 'dragging' | 'settling'>('idle');
  let x = $state(0), y = $state(0), preview = $state<DropTarget | null>(null), returning = $state(false);
  let tree: HTMLDivElement;
  let ghost = $state<{ width: number; height: number; dx: number; dy: number; msgLeft: number } | null>(null);
  let ghostNode = $state<HTMLDivElement>();
  let lockedGrid = '', frozen = false;
  let baseGeometry: DropRow[] = [];
  let baseScrollTop = 0;
  let rowHeight = $state(34);
  type Contact = { id: number; x: number; y: number; touch: boolean; row: Row; node: HTMLElement };
  type PeekContact = { id: number; x: number; y: number; row: Row; node: HTMLElement; rect: DOMRect };
  let contact: Contact | null = null, hold: ReturnType<typeof setTimeout> | undefined;
  let railPeek = $state<RailPeek | null>(null);
  let peekContact: PeekContact | null = null, peekTimer: ReturnType<typeof setTimeout> | undefined;
  let suppressUntil = 0, scrollFrame = 0, lastFrame = 0, destroyed = false;
  const settledHosts = new Set<string>();
  let suppressRowTransition = false;
  // Divided anew, every row is a new one: that is no news. Nor does a drag go on.
  $effect.pre(() => {
    void grouping;
    suppressRowTransition = true;
    untrack(() => { clearPeek(); revealed = null; if (phase !== 'idle') clear(); });
    void tick().then(() => { suppressRowTransition = false; });
  });
  const windowKey = (row: Row): string => row.s.tmuxSession + ':' + row.s.windowIndex;
  const place = (row: Row): PanePlace => ({ host: row.h.name, pane: row.s.pane, window: windowKey(row) });
  const id = (row: Row): string => row.h.name + '|' + row.s.pane;
  $effect(() => {
    const current = [...knownHosts];
    if (current.every((name) => settledHosts.has(name))) return;
    const frame = requestAnimationFrame(() => {
      for (const name of current) settledHosts.add(name);
    });
    return () => cancelAnimationFrame(frame);
  });
  function shouldAnimateRow(host: string): boolean {
    return !prefersReducedMotion() && !suppressRowTransition && phase === 'idle' && settledHosts.has(host);
  }
  function triggerEnterHighlight(node: HTMLElement): void {
    node.classList.remove('row-leaving', 'row-entering');
    node.classList.add('row-entering');
    const cleanup = (e: AnimationEvent): void => {
      if (!e.animationName.endsWith('row-enter-glow')) return;
      node.classList.remove('row-entering');
      node.removeEventListener('animationend', cleanup);
    };
    node.addEventListener('animationend', cleanup);
  }
  function paneEnter(node: HTMLElement, params: { host: string }): TransitionConfig {
    if (!shouldAnimateRow(params.host)) return { duration: 0 };
    const h = node.getBoundingClientRect().height || rowHeight;
    triggerEnterHighlight(node);
    return {
      duration: 300,
      easing: cubicOut,
      css: (t) => `height:${(t * h).toFixed(2)}px;opacity:${Math.min(1, t * 1.45).toFixed(3)};transform:scaleY(${(0.92 + 0.08 * t).toFixed(4)});overflow:hidden`,
    };
  }
  function paneLeave(node: HTMLElement, params: { host: string }): TransitionConfig {
    if (!shouldAnimateRow(params.host)) return { duration: 0 };
    const h = node.getBoundingClientRect().height || rowHeight;
    node.classList.remove('row-entering');
    node.classList.add('row-leaving');
    return {
      duration: MOVE_MS,
      easing: cubicOut,
      css: (t) => `height:${(t * h).toFixed(2)}px;opacity:${Math.max(0, (t - 0.15) / 0.85).toFixed(3)};transform:scaleY(${(0.92 + 0.08 * t).toFixed(4)});overflow:hidden;pointer-events:none`,
    };
  }
  function rowNode(row: Row): HTMLElement | undefined {
    return [...tree.querySelectorAll<HTMLElement>('[data-tree-id]')].find(el => el.dataset['treeId'] === id(row));
  }
  function stopScroll(): void { cancelAnimationFrame(scrollFrame); scrollFrame = 0; lastFrame = 0; }
  function thaw(): void {
    frozenRows = null;
    if (frozen) { tree.style.gridTemplateColumns = lockedGrid; frozen = false; }
  }
  function clear(): void {
    stopScroll(); clearTimeout(hold); thaw();
    source = null; preview = null; phase = 'idle'; contact = null; ghost = null; returning = false;
    baseGeometry = []; baseScrollTop = 0;
  }
  onDestroy(() => { destroyed = true; stopScroll(); clearTimeout(hold); clearTimeout(peekTimer); });
  $effect(() => { if (!rail) clearPeek(); else revealed = null; });
  // Nothing stays open for a row or a host that is gone: it would hold up every drag.
  $effect(() => {
    const shown = new Set([...rows.map(id), ...peers.map((p) => p.name)]);
    if (revealed !== null && !shown.has(revealed)) revealed = null;
    if (railPeek && !shown.has(railPeek.key)) clearPeek();
    if (phase === 'armed' && source && !shown.has(id(source))) { source = null; phase = 'idle'; }
  });
  $effect(() => { if (!railPeek) return; const onScroll = (): void => { if (!peekContact) railPeek = null; }; document.addEventListener('scroll', onScroll, { capture: true, passive: true }); return () => { document.removeEventListener('scroll', onScroll, true); }; });
  $effect(() => {
    if (phase !== 'dragging' && phase !== 'settling') return;
    document.body.classList.add('pane-drag');
    const preventSelection = (e: Event): void => { e.preventDefault(); };
    document.addEventListener('selectstart', preventSelection);
    return () => { document.body.classList.remove('pane-drag'); document.removeEventListener('selectstart', preventSelection); };
  });
  $effect(() => {
    const moving = source;
    const current = moving ? rows.find(r => id(r) === id(moving)) : null;
    if (phase !== 'dragging' || !source) return;
    if (!current?.live || windowKey(current) !== windowKey(source)) void cancel();
    else untrack(updateTarget);
  });
  function capture(row: Row, node: HTMLElement, clientX: number, clientY: number): void {
    // Freeze both the data and grid tracks only once the gesture becomes a drag.
    const style = getComputedStyle(tree), columns = style.gridTemplateColumns;
    const rect = node.getBoundingClientRect();
    const msgRect = node.querySelector<HTMLElement>('.messages')?.getBoundingClientRect();
    const msgLeft = msgRect && msgRect.width > 0 ? Math.max(0, Math.round(msgRect.left - rect.left)) : 0;
    const list = tree.closest('#list');
    rowHeight = Math.round(rect.height) || 34;
    frozenRows = rows.map(r => ({...r, s: {...r.s}}));
    lockedGrid = tree.style.gridTemplateColumns; frozen = true; tree.style.gridTemplateColumns = columns;
    ghost = { width: rect.width, height: rect.height, dx: clientX - rect.left, dy: clientY - rect.top, msgLeft };
    source = row; phase = 'dragging'; x = clientX; y = clientY;
    baseGeometry = [];
    baseScrollTop = list?.scrollTop ?? 0;
    window.getSelection()?.removeAllRanges();
    void tick().then(() => {
      if (phase !== 'dragging') return;
      baseGeometry = measureGeometry();
      baseScrollTop = list?.scrollTop ?? 0;
      updateTarget();
    });
    scrollFrame = requestAnimationFrame(autoScroll);
  }
  function measureGeometry(): DropRow[] {
    const schematicNodes = [...tree.querySelectorAll<HTMLElement>('[data-schematic-id]')];
    const nodes = schematicNodes.length > 0 ? schematicNodes : [...tree.querySelectorAll<HTMLElement>('[data-tree-id]')];
    return nodes.flatMap(node => {
      const key = node.dataset['schematicId'] ?? node.dataset['treeId'];
      const row = (frozenRows ?? rows).find(r => id(r) === key);
      const winAttr = node.dataset['schematicWin'];
      const group = (winAttr ? tree.querySelector<HTMLElement>(`.window-frame[data-schematic-win="${CSS.escape(winAttr)}"]`) : null)
        ?? node.closest<HTMLElement>('.tree-window');
      if (!row || !group) return [];
      const current = rows.find(r => id(r) === id(row));
      const live = row.live && current?.live === true && windowKey(current) === windowKey(row);
      const rowRect = node.getBoundingClientRect();
      const origEl = tree.querySelector<HTMLElement>(`[data-tree-id="${CSS.escape(key ?? '')}"]`);
      const origRect = origEl?.getBoundingClientRect();
      const winRect = group.getBoundingClientRect();
      const machineEl = group.closest<HTMLElement>('.tree-machine');
      const mRect = machineEl?.getBoundingClientRect();
      // Keep full-row horizontal hit width for windows while preserving exact horizontal pane slot rects.
      const windowBox = mRect ? { left: mRect.left, top: winRect.top, width: mRect.width, height: winRect.height } : winRect;
      return [{ ...place(row), live, label: `${row.s.tmuxSession}:${row.s.windowIndex}.${row.s.paneIndex}`,
        box: rowRect, ...(origRect ? { rowBox: origRect } : {}), windowBox, joinRight: 0 }];
    });
  }
  function geometry(): DropRow[] {
    if (baseGeometry.length === 0) return measureGeometry();
    const list = tree.closest('#list');
    const dy = baseScrollTop - (list?.scrollTop ?? baseScrollTop);
    if (dy === 0) return baseGeometry;
    const shift = (b: Box): Box => ({ ...b, top: b.top + dy });
    return baseGeometry.map(r => ({ ...r, box: shift(r.box), ...(r.rowBox ? { rowBox: shift(r.rowBox) } : {}), windowBox: shift(r.windowBox) }));
  }
  function targetAt(clientX: number, clientY: number): DropTarget | null {
    const list = tree.closest('#list');
    if (!source || !list) return null;
    const viewport = list.getBoundingClientRect();
    return pickDrop(place(source), geometry(), viewport, clientX, clientY, preview);
  }
  function updateTarget(): void {
    if (phase === 'dragging' && baseGeometry.length === 0) return;
    preview = targetAt(x, y);
  }
  function dragAt(clientX: number, clientY: number): void { x = clientX; y = clientY; updateTarget(); }
  function edgeScrollSpeed(rect: DOMRect, pointerY: number): number {
    const edge = 40;
    if (pointerY < rect.top + edge) return -Math.min(1, (rect.top + edge - pointerY) / edge);
    if (pointerY > rect.bottom - edge) return Math.min(1, (pointerY - rect.bottom + edge) / edge);
    return 0;
  }
  function autoScroll(time: number): void {
    scrollFrame = 0;
    if (phase !== 'dragging' || !contact) return;
    const list = tree.closest('#list');
    const rect = list?.getBoundingClientRect();
    if (list && rect && x >= rect.left && x < rect.right) {
      const speed = edgeScrollSpeed(rect, y);
      const previous = list.scrollTop, elapsed = lastFrame ? Math.min(32, time - lastFrame) : 16;
      list.scrollTop += speed * elapsed * .32;
      if (list.scrollTop !== previous) updateTarget();
    }
    lastFrame = time; scrollFrame = requestAnimationFrame(autoScroll);
  }
  async function animateGhost(box: Box | undefined): Promise<void> {
    if (!ghostNode || !box || prefersReducedMotion()) return;
    const rect = ghostNode.getBoundingClientRect();
    const animation = ghostNode.animate([
      { transform: `translate3d(${rect.left}px,${rect.top}px,0)`, opacity: Number(getComputedStyle(ghostNode).opacity) },
      { transform: `translate3d(${box.left}px,${box.top}px,0)`, opacity: .25 },
    ], { duration: MOVE_MS, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'forwards' });
    await animation.finished.catch(() => {});
  }
  async function cancel(): Promise<void> {
    if (contact) suppressUntil = Date.now() + 700;
    clearTimeout(hold); stopScroll(); contact = null;
    if (phase === 'settling') return;
    if (phase !== 'dragging') { clear(); return; }
    phase = 'settling'; preview = null; returning = true; suppressUntil = Date.now() + 700;
    await animateGhost(source ? rowNode(source)?.getBoundingClientRect() : undefined);
    if (!destroyed) clear();
  }
  function isDropValid(moving: Row, target: DropTarget): boolean {
    // A polled deletion, disconnect or external move invalidates the frozen target.
    const liveSource = rows.find(r => id(r) === id(moving));
    const liveTarget = rows.find(r => r.h.name === target.row.host && r.s.pane === target.row.pane);
    return liveSource?.live === true && liveTarget?.live === true
      && windowKey(liveSource) === windowKey(moving) && windowKey(liveTarget) === target.row.window;
  }
  function animateRowTransition(el: HTMLElement, moving: Row, before: Map<string | undefined, DOMRect>, ghostRect: DOMRect | undefined): void {
    const key = el.dataset['treeId'];
    const old = key === id(moving) ? (ghostRect ?? before.get(key)) : before.get(key);
    const rect = el.getBoundingClientRect();
    if (old && (Math.abs(old.left - rect.left) > 0.5 || Math.abs(old.top - rect.top) > 0.5)) {
      el.animate(
        [{ transform: `translate3d(${old.left - rect.left}px,${old.top - rect.top}px,0)` }, { transform: 'translate3d(0,0,0)' }],
        { duration: 280, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      );
    }
    const msgEl = el.querySelector<HTMLElement>('.messages');
    if (msgEl && el.dataset['machine'] === moving.h.name) {
      msgEl.animate([{ opacity: 0 }, { opacity: 1 }], { duration: MOVE_MS, easing: 'ease-out' });
    }
  }
  function animateDropResult(moving: Row, before: Map<string | undefined, DOMRect>, ghostRect: DOMRect | undefined): void {
    if (prefersReducedMotion()) return;
    for (const el of tree.querySelectorAll<HTMLElement>('[data-tree-id]')) {
      animateRowTransition(el, moving, before, ghostRect);
    }
    const result = rowNode(moving);
    if (result) result.animate([{ backgroundColor: 'var(--accent-bg)' }, { backgroundColor: 'transparent' }], { duration: 480, easing: 'ease-out' });
  }
  async function drop(target: DropTarget | null): Promise<void> {
    const moving = source;
    if (!moving || !target || !isDropValid(moving, target)) { await cancel(); return; }
    stopScroll(); clearTimeout(hold); contact = null; phase = 'settling'; preview = target; suppressUntil = Date.now() + 700;
    const before = new Map([...tree.querySelectorAll<HTMLElement>('[data-tree-id]')].map(el => [el.dataset['treeId'], el.getBoundingClientRect()]));
    const success = await onmove(moving.h, moving.s.pane, target.row.pane, target.mode);
    if (destroyed) return;
    if (!success) {
      preview = null; returning = true;
      await animateGhost(rowNode(moving)?.getBoundingClientRect());
      if (!destroyed) clear();
      return;
    }
    const ghostRect = ghostNode?.getBoundingClientRect();
    suppressRowTransition = true;
    clear();
    await tick();
    suppressRowTransition = false;
    if (destroyed) return;
    animateDropResult(moving, before, ghostRect);
  }
  function beginMouse(e: PointerEvent, row: Row, node: HTMLElement): void {
    if (!peekContact && railPeek) railPeek = null;
    if (rail || byProject || revealed !== null) return;
    if (e.pointerType === 'touch' || !row.live || busy || phase === 'settling' || phase === 'armed' || e.button !== 0) return;
    e.preventDefault();
    contact = { id: e.pointerId, x: e.clientX, y: e.clientY, touch: false, row, node };
    if (e.isTrusted) node.setPointerCapture(e.pointerId);
  }
  function moveMouse(e: PointerEvent): void {
    if (!contact || contact.touch || e.pointerId !== contact.id) return;
    if (phase !== 'dragging' && Math.hypot(e.clientX-contact.x, e.clientY-contact.y) > 6) {
      capture(contact.row, contact.node, contact.x, contact.y);
      x = e.clientX; y = e.clientY;
      e.preventDefault();
    } else if (phase === 'dragging') { e.preventDefault(); dragAt(e.clientX, e.clientY); }
  }
  function endMouse(e: PointerEvent): void {
    if (!contact || contact.touch || contact.id !== e.pointerId) return;
    if (phase === 'dragging') {
      dragAt(e.clientX, e.clientY); void drop(preview);
    } else { contact = null; clearTimeout(hold); }
  }
  function clearPeek(suppress = false): void { clearTimeout(peekTimer); peekContact = null; if (railPeek) { railPeek = null; if (suppress) suppressUntil = Date.now() + 700; } }
  function showRailPeek(row: Row, node: HTMLElement): DOMRect {
    const rect = node.getBoundingClientRect();
    const top = Math.max(4, Math.min(rect.top, window.innerHeight - rect.height - 4));
    railPeek = { key: id(row), session: row.s, live: row.live, selected: selected === row.h.name + row.s.pane, request: requestLine(row.s), response: agentLine(row.s, row.live).text, place: rowPlace(row.s, row.h.name, byProject), top, left: rect.right, height: rect.height };
    return rect;
  }
  function openRailPeek(c: PeekContact): void { if (!destroyed && peekContact === c && c.node.isConnected && rail) c.rect = showRailPeek(c.row, c.node); }
  function hoverPeek(e: PointerEvent, row: Row, node: HTMLElement): void { if (rail && e.pointerType === 'mouse' && phase === 'idle' && !peekContact) showRailPeek(row, node); }
  function leavePeek(e: PointerEvent, row: Row): void { if (e.pointerType === 'mouse' && !peekContact && railPeek?.key === id(row)) railPeek = null; }
  function startRailPeek(e: TouchEvent, row: Row, node: HTMLElement): void {
    if (e.touches.length !== 1) { clearPeek(true); return; }
    const t = e.touches[0];
    if (!t || busy) return;
    clearPeek();
    const c: PeekContact = { id: t.identifier, x: t.clientX, y: t.clientY, row, node, rect: node.getBoundingClientRect() };
    peekContact = c;
    peekTimer = setTimeout(() => { openRailPeek(c); }, 500);
  }
  function movePeek(e: TouchEvent): boolean {
    if (!peekContact) return false;
    if (e.touches.length !== 1) { clearPeek(true); return true; }
    const t = [...e.touches].find(pt => pt.identifier === peekContact?.id);
    if (!t) return true;
    if (!railPeek) { if (Math.hypot(t.clientX - peekContact.x, t.clientY - peekContact.y) > 10) clearPeek(); return true; }
    e.preventDefault();
    const r = peekContact.rect;
    if (t.clientX < r.left - 8 || t.clientX > r.right + 16 || t.clientY < r.top - 8 || t.clientY > r.bottom + 8) clearPeek(true);
    return true;
  }
  function endPeek(e: TouchEvent): boolean {
    if (!peekContact) return false;
    const t = [...e.changedTouches].find(pt => pt.identifier === peekContact?.id);
    if (!t) return true;
    const row = railPeek ? peekContact.row : null;
    clearPeek(Boolean(row));
    if (row) { e.preventDefault(); onopen(row.h, row.s.pane); }
    return true;
  }
  function bindDrag(node: HTMLElement, row: Row): { destroy: () => void; update: (next: Row) => void } {
    let destroyed = false;
    const down = (e: PointerEvent): void => { beginMouse(e, row, node); };
    const touch = (e: TouchEvent): void => {
      if (rail) { startRailPeek(e, row, node); return; }
      if (e.touches.length !== 1) { void cancel(); return; }
      const t = e.touches[0];
      if (!t || busy || phase === 'settling' || byProject || !row.live || revealed !== null) return;
      clearTimeout(hold);
      contact = { id: t.identifier, x: t.clientX, y: t.clientY, touch: true, row, node };
      hold = setTimeout(() => {
        if (!destroyed && contact?.touch && contact.node === node && node.isConnected && !busy && phase === 'idle' && revealed === null && row.live) {
          capture(row, node, contact.x, contact.y);
        }
      }, 320);
    };
    node.addEventListener('pointerdown', down); node.addEventListener('touchstart', touch, { passive: true });
    return { update(next) { row = next; }, destroy() { destroyed = true; node.removeEventListener('pointerdown', down); node.removeEventListener('touchstart', touch); } };
  }
  onMount(() => {
    const moveTouch = (e: TouchEvent): void => {
      if (movePeek(e) || !contact?.touch) return;
      if (e.touches.length !== 1) { void cancel(); return; }
      const t = [...e.touches].find(t => t.identifier === contact?.id);
      if (!t) return;
      if (phase !== 'dragging') { if (Math.hypot(t.clientX-contact.x, t.clientY-contact.y) > 8) { contact = null; clearTimeout(hold); } return; }
      e.preventDefault(); dragAt(t.clientX, t.clientY);
    };
    const endTouch = (e: TouchEvent): void => {
      if (endPeek(e) || !contact?.touch) return;
      const t = [...e.changedTouches].find(t => t.identifier === contact?.id);
      if (!t) return;
      clearTimeout(hold);
      if (phase === 'dragging') { e.preventDefault(); dragAt(t.clientX, t.clientY); void drop(preview); }
      else contact = null;
    };
    const cancelTouch = (): void => { clearPeek(true); void cancel(); };
    const extraTouch = (e: TouchEvent): void => { if (e.touches.length > 1) { clearPeek(true); if (contact) void cancel(); } };
    const hide = (): void => { if (document.hidden) { clearPeek(true); void cancel(); } };
    const resize = (): void => { clearPeek(true); if (phase !== 'settling') void cancel(); };
    document.addEventListener('touchmove', moveTouch, { passive: false });
    document.addEventListener('touchend', endTouch, { passive: false });
    document.addEventListener('touchcancel', cancelTouch);
    document.addEventListener('touchstart', extraTouch, { passive: true });
    document.addEventListener('visibilitychange', hide);
    window.addEventListener('resize', resize);
    return () => {
      document.removeEventListener('touchmove', moveTouch); document.removeEventListener('touchend', endTouch);
      document.removeEventListener('touchcancel', cancelTouch); document.removeEventListener('touchstart', extraTouch); document.removeEventListener('visibilitychange', hide); window.removeEventListener('resize', resize);
    };
  });
  function armedSwapTarget(moving: Row, row: Row): DropTarget | null {
    const target = geometry().find(r => r.host === row.h.name && r.pane === row.s.pane);
    if (!target || !target.live || target.host !== moving.h.name || target.pane === moving.s.pane) return null;
    return { row: target, mode: 'swap', box: target.box, label: `Swap with ${target.label}`, insideWindow: target.window === windowKey(moving) };
  }
  function choose(e: MouseEvent, row: Row): void {
    if (Date.now() < suppressUntil || phase === 'settling' || phase === 'dragging' || busy) { e.preventDefault(); return; }
    if (e.shiftKey && e.detail === 0 && row.live && !byProject) { source = source && id(source) === id(row) ? null : row; phase = source ? 'armed' : 'idle'; return; }
    if (phase === 'armed' && source) void drop(armedSwapTarget(source, row));
    else onopen(row.h, row.s.pane);
  }
  function sessionLayout(session: { name: string; windows: { index: string; children: Row[] }[] }): LayoutWindow[] {
    return session.windows.map((w) => ({
      key: `${session.name}:${w.index}`,
      index: w.index,
      panes: w.children.map((r) => ({ pane: r.s.pane, label: `${session.name}:${w.index}.${r.s.paneIndex}`, agent: r.s.agent, proj: base(r.s.cwd) })),
    }));
  }
  function leftInsertion(
    session: { name: string; windows: { index: string; children: Row[] }[] },
    target: DropTarget | null,
  ): { pane: string; side: 'before' | 'after' } | null {
    if (!target || target.mode === 'swap' || target.mode === 'new-window') return null;
    if (target.mode === 'before' || target.mode === 'after') {
      return { pane: target.row.pane, side: target.mode };
    }
    const win = session.windows.find((w) => `${session.name}:${w.index}` === target.row.window);
    if (!win || !win.children.length) return null;
    if (target.mode === 'window-before') return { pane: win.children[0]!.s.pane, side: 'before' };
    if (target.mode === 'window-after') return { pane: win.children.at(-1)!.s.pane, side: 'after' };
    return null;
  }
</script>

<svelte:window onpointermove={moveMouse} onpointerup={endMouse}
  onpointercancel={(e) => { if (e.pointerType !== 'touch') void cancel(); }}
  onblur={() => { clearPeek(); void cancel(); }}
  onkeydowncapture={(e) => {
    // Capture phase: this Escape belongs to the drag. It must not also close the
    // open terminal (App) or reach the agent through the terminal's editor.
    if (e.key === 'Escape' && (phase !== 'idle' || contact)) { e.preventDefault(); e.stopPropagation(); void cancel(); }
  }} />
<div class="pane-tree" bind:this={tree} class:dragging={phase === 'dragging' || phase === 'settling'} style:--msg-left={ghost && ghost.msgLeft > 0 ? `${ghost.msgLeft}px` : undefined}>
{#each groups as group (group.key)}
  {@const host = group.host}
  {@const hostDragging = (phase === 'dragging' || phase === 'settling') && source?.h.name === host?.name}
  <div class="tree-machine" class:host-dragging={hostDragging} class:unavailable={source !== null && source.h.name !== host?.name}>
    {#if host}
    <SwipeRow open={!rail && revealed === host.name} enabled={!rail && !busy && phase === 'idle' && onlineHosts.has(host.name)} onreveal={(open) => { revealed = open ? host.name : null; }}>
      {#snippet actions()}
        <button onclick={() => create(host, 'window', null)}>New window</button>
        <button disabled={!group.hasLive} onclick={() => create(host, 'pane', null)}>New pane</button>
      {/snippet}
      <div class="machine"><h2><button aria-label={`Actions for ${host.name}`} aria-expanded={!rail && revealed === host.name} onclick={() => { if (!rail && onlineHosts.has(host.name)) revealed = revealed === host.name ? null : host.name; }}>{host.name}</button></h2>{#if machineStats}<div class="machine-stats">{@render machineStats(host)}</div>{/if}{#if machineStatus}<div class="machine-status">{@render machineStatus(host)}</div>{/if}</div>
    </SwipeRow>
    {:else}<div class="machine project"><h2>{group.title}</h2>{#if group.held && !rail}<span class="held" title="Unread messages of agents that have ended. Whoever goes on with their conversation gets them; after 30 days they are deleted.">{group.held} held</span>{/if}</div>{/if}
    {#each group.sessions as session (session.name)}
      {@const sessionDragging = hostDragging && source !== null && source.s.tmuxSession === session.name}
      {@const sim = sessionDragging && source ? simulateLayout(sessionLayout(session), source.s.pane, preview, rowHeight) : null}
      {@const leftInsert = sessionDragging ? leftInsertion(session, preview) : null}
      <div class="tree-session" class:flat={group.sessions.length === 1}>{#if group.sessions.length > 1}<div class="tree-label">{session.name}</div>{/if}
        <div class="session-windows">
          {#if sim && ghost && ghost.msgLeft > 0}<SchematicOverlay {sim} host={host?.name ?? ''} />{/if}
        {#each session.windows as window (window.index)}
          {@const winKey = session.name + ':' + window.index}
          <div class="tree-window" data-window={winKey}>
            {#each window.children as row (id(row))}
              {@const previewLine = agentLine(row.s, row.live)}
              {@const place = rowPlace(row.s, row.h.name, byProject)}
              <div class="tree-row-slot" in:paneEnter|global={{ host: row.h.name }} out:paneLeave|global={{ host: row.h.name }}>
              <SwipeRow open={!rail && revealed === id(row)} enabled={!rail && !busy && phase === 'idle' && row.live} onreveal={(open) => { revealed = open ? id(row) : null; }}>
                {#snippet actions()}
                  <button onclick={() => create(row.h, 'window', row.s)}>New window</button>
                  <button onclick={() => create(row.h, 'pane', row.s)}>New pane</button>
                {/snippet}
              <button data-tree-id={id(row)} data-machine={row.h.name} data-drop-pane={row.s.pane}
                class="tree-pane row {row.live ? row.s.state : 'stale'}" class:sel={selected === row.h.name + row.s.pane}
                class:ind-unseen={row.live && row.s.unseen}
                class:drag-source={source !== null && id(source) === id(row) && hostDragging}
                class:insert-above={leftInsert?.pane === row.s.pane && leftInsert.side === 'before'}
                class:insert-below={leftInsert?.pane === row.s.pane && leftInsert.side === 'after'}
                class:armed={phase === 'armed' && source !== null && id(source) === id(row)}
                class:rail-peeking={railPeek?.key === id(row)}
                aria-label={rail ? rowName(row.s, row.live) : undefined} aria-current={selected === row.h.name + row.s.pane ? 'true' : undefined}
                aria-pressed={phase === 'armed' && source !== null && id(source) === id(row) ? true : undefined}
                use:bindDrag={row} onclick={(e) => { choose(e, row); }} oncontextmenu={(e) => { e.preventDefault(); if (!rail && phase === 'idle' && row.live) revealed = id(row); }}
                onpointerenter={(e) => { hoverPeek(e, row, e.currentTarget); }} onpointerleave={(e) => { leavePeek(e, row); }}
                onlostpointercapture={() => { if (contact && !contact.touch) void cancel(); }}
                title={rail ? undefined : byProject ? 'Swipe left or right-click for actions' : 'Swipe left or right-click for actions · Hold to drag · Shift+Enter to select for swap'} draggable="false">
                <span class="ag {row.s.agent}"><AgentIcon agent={row.s.agent} account={row.s.agent==='codex'?codexAccounts[row.h.name]:undefined} working={row.live && row.s.agent !== 'shell' && row.s.state === 'working' && row.s.pendingQuestions === 0} /><span class="st" title={rail ? undefined : (row.s.task ? (row.s.task.finished_at === null ? 'Elapsed time' : 'Last task duration') : 'Task timing unavailable')}>{row.live ? taskTime(row.s.task,now) : ''}</span></span>
                <span class="main"><span class="proj" class:problem={place.note !== ''} title={place.note || row.s.cwd}>{place.main}</span><span class="br" title={byProject ? row.s.cwd : row.s.branch}>{place.sub}</span>{#if row.s.unread}<span class="mail" class:stuck={row.live && missesMail(row.s)} title={mailNote(row.s)}>{row.s.unread} new</span>{/if}</span>
                <span class="messages">
                  <FlipLine class="request-preview" title={row.s.latestRequest || row.s.message || row.s.tool} text={requestLine(row.s)} />
                  <FlipLine class="response-preview" ticker title={previewLine.title} text={previewLine.text} />
                </span>
              </button>
              </SwipeRow>
              </div>
            {/each}
          </div>
        {/each}
        </div>
      </div>
    {:else}{#if host && knownHosts.has(host.name)}{#if onlineHosts.has(host.name)}<button type="button" class="tree-pane row empty-host empty-action" disabled={busy} onclick={() => create(host, 'window', null)} title="Start new tmux session in ~"><span class="ag"><span class="add-ic" aria-hidden="true">+</span></span><span class="main"><span class="proj">New session</span><span class="br">~</span></span></button>{:else}<div class="tree-pane row empty-host"><span class="ag"><span>-</span></span><span class="main"><span class="proj">no panes</span><span class="br">-</span></span></div>{/if}{/if}{/each}
  </div>
{:else}<div class="empty">no panes</div>{/each}
</div>
<DragOverlay {phase} {ghost} {source} {preview} {returning} {x} {y} bind:ghostNode />
<RailPeekOverlay peek={railPeek} />

<style>
  :global(body.pane-drag), :global(body.pane-drag *) { user-select:none!important; -webkit-user-select:none!important; -webkit-touch-callout:none!important; cursor:grabbing!important; }
  .pane-tree { --item-gap:9px; display:grid; grid-template-columns:40px minmax(0,.68fr) minmax(0,2.32fr); }
  .tree-machine,.tree-session,.session-windows,.tree-window,.tree-row-slot,.tree-pane { display:grid; grid-template-columns:subgrid; grid-column:1 / -1; min-width:0; }
  .tree-row-slot { position:relative; transform-origin:center center; }
  .tree-row-slot::after { content:''; position:absolute; inset:0; pointer-events:none; z-index:6; opacity:0; }
  .tree-row-slot:global(.row-entering)::after { animation:row-enter-glow 1150ms cubic-bezier(0.22, 1, 0.36, 1) forwards; }
  .tree-row-slot:global(.row-leaving)::after { opacity:1; background:oklch(from var(--err) l c h / 0.18); box-shadow:inset 3px 0 0 oklch(from var(--err) l c h / 0.75); }
  @keyframes row-enter-glow {
    0% { opacity:1; background:oklch(from var(--work) l c h / 0.30); box-shadow:inset 3px 0 0 var(--work), inset 0 1px 0 oklch(from var(--work) l c h / 0.42), inset 0 -1px 0 oklch(from var(--work) l c h / 0.42); }
    35% { opacity:1; background:oklch(from var(--work) l c h / 0.22); box-shadow:inset 3px 0 0 oklch(from var(--work) l c h / 0.90), inset 0 1px 0 oklch(from var(--work) l c h / 0.26), inset 0 -1px 0 oklch(from var(--work) l c h / 0.26); }
    100% { opacity:0; background:oklch(from var(--work) l c h / 0); box-shadow:inset 0 0 0 0 transparent; }
  }
  .tree-machine > .machine,.tree-session > .tree-label,.empty { grid-column:1 / -1; }
  .empty-host { color:var(--dim); cursor:default; }
  .empty-action { cursor:pointer; } .empty-action:hover,.empty-action:active { color:var(--fg); background:var(--row); }
  .add-ic { width:20px; height:20px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--work); font-size:calc(14px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; justify-content:center; grid-row:1 / 3; }
  .tree-session > .tree-label { padding-left:8px; }
  .tree-machine { position:relative; padding-top:var(--host-gap,18px); user-select:none; -webkit-user-select:none; -webkit-touch-callout:none; transition:opacity var(--move) var(--glide); }
  .tree-machine:first-child { padding-top:0; }
  .tree-label { display:block; font-family:var(--mono); font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(16px * var(--ui-scale, 1)); color:var(--dim); padding:0 5px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; text-align:left; max-width:100%; }
  .machine { --host-bg:var(--row); display:grid; grid-column:1 / -1; grid-template-columns:subgrid; align-items:center; box-sizing:border-box; min-width:0; height:calc(24px * var(--ui-scale, 1)); margin:0 0 2px; padding:0; background:var(--host-bg); color:var(--fg); font-family:var(--mono); font-weight:700; font-size:calc(12px * var(--ui-scale, 1)); line-height:calc(18px * var(--ui-scale, 1)); letter-spacing:.03em; }
  .machine h2 button { padding:0; border:0; background:none; color:inherit; font:inherit; letter-spacing:inherit; cursor:pointer; }
  .machine h2 button:focus-visible { color:var(--work); outline:none; }
  .machine h2 { grid-column:1 / 3; grid-row:1; margin:0; padding:0 var(--item-gap) 0 10px; text-align:left; font:inherit; font-size:calc(14px * var(--ui-scale, 1)); line-height:calc(18px * var(--ui-scale, 1)); min-width:0; overflow:hidden; text-overflow:clip; white-space:nowrap; -webkit-mask-image:linear-gradient(to right,var(--black) calc(100% - 12px),transparent); mask-image:linear-gradient(to right,var(--black) calc(100% - 12px),transparent); }
  .machine.project h2 { grid-column:1 / -1; }
  .held { grid-column:3 / -1; grid-row:1; justify-self:end; padding-right:7px; color:var(--need); font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); }
  .mail { grid-area:2 / 2; padding-left:4px; font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(14px * var(--ui-scale, 1)); color:var(--work); white-space:nowrap; } .mail.stuck { color:var(--need); font-weight:700; }
  .machine-stats { grid-column:3 / -1; grid-row:1; min-width:0; display:grid; grid-template-columns:repeat(3,minmax(0,1fr)) min(25%, calc(36px * var(--ui-scale, 1))); align-items:center; gap:var(--item-gap); padding-right:7px; }
  .machine-status { grid-column:1 / 3; grid-row:1; justify-self:end; padding:0 var(--item-gap) 0 6px; background:var(--host-bg,var(--row)); color:var(--dim); font-family:var(--mono); font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(18px * var(--ui-scale, 1)); letter-spacing:0; z-index:1; }
  .tree-pane.row { --row-bg:var(--bg); position:relative; grid-template-columns:subgrid; grid-template-rows:calc(14px * var(--ui-scale, 1)) calc(14px * var(--ui-scale, 1)); gap:0; min-width:0; min-height:calc(38px * var(--ui-scale, 1)); padding:6px 7px 6px 0; align-items:center; align-content:center; touch-action:pan-y; cursor:grab; transition:opacity var(--move) var(--glide); }
  .tree-pane.row.sel { --row-bg:var(--accent-wash); }
  .tree-pane.row.needs_you { --row-bg:var(--need-bg); }
  .tree-pane > * { grid-row:1; }
  .tree-pane .ag { font-size:calc(10px * var(--ui-scale, 1)); grid-column:1; grid-row:1 / 3; display:grid; grid-template-rows:subgrid; gap:0; width:40px; align-items:center; justify-items:center; text-align:center; padding:0; line-height:calc(14px * var(--ui-scale, 1)); }
  .tree-pane .ag .st { position:relative; z-index:3; font-family:var(--mono); font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(14px * var(--ui-scale, 1)); height:calc(14px * var(--ui-scale, 1)); align-self:center; white-space:nowrap; }
  .tree-pane .main { display:grid; grid-column:2; grid-row:1 / 3; grid-template-columns:minmax(0,1fr) auto; grid-template-rows:subgrid; align-items:center; gap:0; padding:0 var(--item-gap) 0 4px; }
  .empty-host .main { grid-column:2 / -1; align-self:center; display:flex; align-items:center; gap:var(--item-gap); }
  .tree-pane .proj,.tree-pane .br { min-width:0; white-space:nowrap; overflow:hidden; text-overflow:clip; -webkit-mask-image:linear-gradient(to right,var(--black) calc(100% - 8px),transparent); mask-image:linear-gradient(to right,var(--black) calc(100% - 8px),transparent); }
  .tree-pane.empty-host .proj,.tree-pane.empty-host .br { -webkit-mask-image:none; mask-image:none; }
  .tree-pane .proj { grid-area:1 / 1 / 2 / 3; font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(14px * var(--ui-scale, 1)); height:calc(14px * var(--ui-scale, 1)); }
  .tree-pane .br { grid-area:2 / 1; font-size:calc(10px * var(--ui-scale, 1)); line-height:calc(14px * var(--ui-scale, 1)); height:calc(14px * var(--ui-scale, 1)); }
  .messages { grid-column:3 / -1; grid-row:1 / 3; display:grid; grid-template-rows:subgrid; min-width:0; padding-right:1px; align-items:center; transition:opacity var(--state) ease; }
  .messages :global(.request-preview),.messages :global(.response-preview) { color:var(--dim); font-family:var(--mono); font-size:calc(10px * var(--ui-scale, 1)); --line-h:calc(14px * var(--ui-scale, 1)); line-height:calc(14px * var(--ui-scale, 1)); }
  /* What you asked leads; what the agent says follows, one step quieter. */
  .messages :global(.request-preview) { color:var(--fg); }
  .tree-pane.ind-unseen::before { content:''; position:absolute; left:0; top:calc(6px + 7px * var(--ui-scale, 1)); transform:translateY(-50%); width:7px; height:8px; clip-path:polygon(0 0, 100% 50%, 0 100%); background:var(--ind-check-fg); pointer-events:none; z-index:4; }
  .tree-pane .proj.problem { color:var(--err); }
  .tree-pane.ind-unseen .proj { color:var(--ind-check-fg); }
  .tree-pane.ind-unseen .br { color:var(--ind-check-dim); }
  .tree-pane.ind-unseen .messages :global(.request-preview) { color:var(--ind-check-dim); }
  .tree-pane.ind-unseen .messages :global(.response-preview) { color:var(--ind-check-fg); }
  .tree-pane.needs_you:not(.ind-unseen) .messages :global(.response-preview) { color:var(--need); }
  .host-dragging .tree-pane .ag,
  .host-dragging .tree-pane .main { transition:opacity var(--state) ease; }
  .host-dragging .tree-pane .messages { opacity:0; pointer-events:none; }
  .host-dragging .tree-pane.drag-source .ag,
  .host-dragging .tree-pane.drag-source .main { opacity:.42; }
  /* Subtle insertion marker on the left (agent + dir/branch) columns during drag */
  .tree-pane.insert-above::after,
  .tree-pane.insert-below::after { content:''; position:absolute; left:8px; width:calc(var(--msg-left, 100%) - 16px); height:2px; border-radius:1px; background:var(--work); box-shadow:0 0 6px oklch(from var(--work) l c h / 0.55); pointer-events:none; z-index:5; animation:insert-in var(--state) ease; }
  .tree-pane.insert-above::after { top:-1px; }
  .tree-pane.insert-below::after { bottom:-1px; }
  .session-windows { position:relative; }
  .tree-window { position:relative; }
  @keyframes insert-in {
    from { opacity:0; transform:scaleX(0.85); }
    to { opacity:1; transform:scaleX(1); }
  }
  @media (prefers-reduced-motion:reduce) {
    .tree-pane.insert-above::after,.tree-pane.insert-below::after,.tree-row-slot:global(.row-entering)::after { animation:none; }
  }
  .tree-machine.unavailable { opacity:.35; }
  .tree-pane.armed { box-shadow:inset 0 0 0 1px var(--work); }
  :global([data-side='compact']) .pane-tree { grid-template-columns:40px minmax(0,1fr); }
  :global([data-side='compact']) .messages, :global([data-side='compact']) .machine-status { display:none; }
  :global([data-side='compact']) .machine h2 { grid-column:1; padding:0 2px 0 6px; font-size:calc(12px * var(--ui-scale, 1)); }
  :global([data-side='compact']) .machine-stats { grid-column:2 / -1; gap:4px; padding:0 7px 0 4px; }
  :global([data-side='rail']) .pane-tree { grid-template-columns:40px; }
  :global([data-side='rail']) .messages,
  :global([data-side='rail']) .main,
  :global([data-side='rail']) .machine-stats,
  :global([data-side='rail']) .machine-status { display:none; }
  :global([data-side='rail']) .tree-pane.row { padding:6px 0; }
  :global([data-side='rail']) .tree-pane.row.rail-peeking { --row-bg:var(--row); background:var(--row-bg); }
  :global([data-side='rail']) .tree-pane.row.sel.rail-peeking { --row-bg:var(--accent-wash); }
  :global([data-side='rail']) .machine h2 { grid-column:1; padding:0 2px; text-align:center; font-size:calc(10px * var(--ui-scale, 1)); }
</style>
