<script lang="ts">
  import { onMount } from 'svelte';
  import { boundedDragOffset, middleDragAxis, stepSnapIndex } from './vkb-gesture';
  import VkbKey, { NUM_ROW, type CharHandlers, type CharVisualState } from './VkbKey.svelte';
  import VkbModButton from './VkbModButton.svelte';

  interface Props {
    hidden: boolean;
    disabled: boolean;
    ready: boolean;
    shiftActive: boolean;
    popupOpen: boolean;
    charState: CharVisualState;
    charHandlers: CharHandlers;
    resetEpoch: number;
    oncopy: () => void;
    onpaste: () => void;
    onkey: (key: string) => void;
    onflush: () => void;
    ondismiss: () => void;
    onpopchange: (open: boolean) => void;
  }

  interface ShortcutSpec {
    id: string;
    label: string;
    aria: string;
    icon?: 'copy' | 'paste';
    run: () => void;
  }

  interface MidScroll {
    id: number;
    startX: number;
    startY: number;
    startSnap: number;
    axis: 'pending' | 'horizontal' | 'down';
  }

  let {
    hidden,
    disabled,
    ready,
    shiftActive,
    popupOpen,
    charState,
    charHandlers,
    resetEpoch,
    oncopy,
    onpaste,
    onkey,
    onflush,
    ondismiss,
    onpopchange,
  }: Props = $props();

  const LEFT_SHORTCUTS: readonly ShortcutSpec[] = [
    { id: 'sc-copy', label: 'copy', aria: 'Copy terminal text', icon: 'copy', run: () => { onflush(); oncopy(); } },
    { id: 'sc-paste', label: 'paste', aria: 'Paste clipboard', icon: 'paste', run: () => { onflush(); onpaste(); } },
    { id: 'sc-a', label: '^A', aria: 'Ctrl+A', run: () => { onflush(); onkey('C-a'); } },
    { id: 'sc-e', label: '^E', aria: 'Ctrl+E', run: () => { onflush(); onkey('C-e'); } },
    { id: 'sc-u', label: '^U', aria: 'Ctrl+U', run: () => { onflush(); onkey('C-u'); } },
    { id: 'sc-k', label: '^K', aria: 'Ctrl+K', run: () => { onflush(); onkey('C-k'); } },
    { id: 'sc-w', label: '^W', aria: 'Ctrl+W', run: () => { onflush(); onkey('C-w'); } },
    { id: 'sc-y', label: '^Y', aria: 'Ctrl+Y', run: () => { onflush(); onkey('C-y'); } },
    { id: 'sc-del', label: 'Del', aria: 'Delete', run: () => { onflush(); onkey('DC'); } },
    { id: 'sc-j', label: '^J', aria: 'Ctrl+J', run: () => { onflush(); onkey('C-j'); } },
  ];

  const RIGHT_SHORTCUTS: readonly ShortcutSpec[] = [
    { id: 'sc-c', label: '^C', aria: 'Ctrl+C', run: () => { onflush(); onkey('C-c'); } },
    { id: 'sc-d', label: '^D', aria: 'Ctrl+D', run: () => { onflush(); onkey('C-d'); } },
    { id: 'sc-z', label: '^Z', aria: 'Ctrl+Z', run: () => { onflush(); onkey('C-z'); } },
    { id: 'sc-l', label: '^L', aria: 'Ctrl+L', run: () => { onflush(); onkey('C-l'); } },
    { id: 'sc-r', label: '^R', aria: 'Ctrl+R', run: () => { onflush(); onkey('C-r'); } },
    { id: 'sc-g', label: '^G', aria: 'Ctrl+G', run: () => { onflush(); onkey('C-g'); } },
    { id: 'sc-b', label: '^B', aria: 'Ctrl+B', run: () => { onflush(); onkey('C-b'); } },
    { id: 'sc-o', label: '^O', aria: 'Ctrl+O', run: () => { onflush(); onkey('C-o'); } },
    { id: 'sc-pgup', label: 'Pg↑', aria: 'Page Up', run: () => { onflush(); onkey('PPage'); } },
    { id: 'sc-pgdn', label: 'Pg↓', aria: 'Page Down', run: () => { onflush(); onkey('NPage'); } },
  ];

  let midBox = $state<HTMLDivElement>();
  let midTrack = $state<HTMLDivElement>();
  let scrollX = $state(0);
  let snapIndex = $state(1);
  let scrolling = $state(false);
  let midScroll: MidScroll | null = null;

  function maxScroll(): number {
    if (!midBox || !midTrack) return 0;
    return Math.max(0, midTrack.offsetWidth - midBox.clientWidth);
  }

  function snapPoints(): readonly [number, number, number] {
    const max = maxScroll();
    return [0, Math.round(max / 2), max];
  }

  export function syncSnap(): void {
    const snaps = snapPoints();
    scrollX = snaps[snapIndex] ?? 0;
  }

  export function getSnapIndex(): number {
    return snapIndex;
  }

  export function beginDrag(): number {
    scrolling = true;
    return snapIndex;
  }

  export function drag(startSnap: number, dx: number): void {
    scrollX = boundedDragOffset(startSnap, dx, snapPoints());
  }

  export function endDrag(startSnap: number, dx: number): void {
    const snaps = snapPoints();
    scrolling = false;
    snapIndex = stepSnapIndex(startSnap, dx, snaps.length);
    scrollX = snaps[snapIndex] ?? 0;
  }

  export function cancelDrag(): void {
    scrolling = false;
    syncSnap();
  }

  export function reset(): void {
    midScroll = null;
    scrolling = false;
  }

  onMount(() => {
    syncSnap();
    const observer = new ResizeObserver(() => {
      if (!scrolling) syncSnap();
    });
    if (midBox) observer.observe(midBox);
    return () => { observer.disconnect(); };
  });

  function midDown(e: PointerEvent): void {
    e.preventDefault();
    if (disabled || popupOpen) return;
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    midScroll = { id: e.pointerId, startX: e.clientX, startY: e.clientY, startSnap: snapIndex, axis: 'pending' };
  }

  function midMove(e: PointerEvent): void {
    if (!midScroll || midScroll.id !== e.pointerId) return;
    e.preventDefault();
    const dx = e.clientX - midScroll.startX;
    const dy = e.clientY - midScroll.startY;
    if (midScroll.axis === 'pending') {
      const next = middleDragAxis(dx, dy);
      if (next === 'down') { midScroll.axis = 'down'; ondismiss(); return; }
      if (next === 'horizontal') { midScroll.axis = 'horizontal'; scrolling = true; }
    }
    if (midScroll.axis === 'horizontal') drag(midScroll.startSnap, dx);
  }

  function midUp(e: PointerEvent): void {
    if (!midScroll || midScroll.id !== e.pointerId) return;
    e.preventDefault();
    const s = midScroll;
    midScroll = null;
    if (s.axis === 'horizontal') endDrag(s.startSnap, e.clientX - s.startX);
  }

  function midCancel(e: PointerEvent): void {
    if (midScroll?.id !== e.pointerId) return;
    const wasHoriz = midScroll.axis === 'horizontal';
    midScroll = null;
    if (wasHoriz) cancelDrag();
  }
</script>

<div
  class="vkb-mid"
  class:vkb-hidden={hidden}
  role="group"
  aria-label="Number and shortcut row"
  bind:this={midBox}
  onpointerdown={midDown}
  onpointermove={midMove}
  onpointerup={midUp}
  onpointercancel={midCancel}
  onlostpointercapture={midCancel}
>
  <div class="vkb-num-track" bind:this={midTrack} class:dragging={scrolling || !ready} style:transform={`translateX(${-scrollX}px)`}>
    <div class="vkb-row vkb-num-page">
      {#each LEFT_SHORTCUTS as sc (sc.id)}
        <VkbModButton
          label={sc.label}
          ariaLabel={sc.aria}
          extraClass="vkb-sc"
          icon={sc.icon}
          scrollable={true}
          {disabled}
          {resetEpoch}
          onaction={sc.run}
          {ondismiss}
          {onpopchange}
          onhscrollstart={beginDrag}
          onhscrollmove={drag}
          onhscrollend={endDrag}
          onhscrollcancel={cancelDrag}
        />
      {/each}
    </div>
    <div class="vkb-row vkb-num-page vkb-num-main">
      {#each NUM_ROW as key, i (key.label + i)}
        <VkbKey id={`n-${i}`} keySpec={key} scrollTarget="num" extraClass="vkb-num-key" {shiftActive} {charState} {charHandlers} {disabled} />
      {/each}
    </div>
    <div class="vkb-row vkb-num-page">
      {#each RIGHT_SHORTCUTS as sc (sc.id)}
        <VkbModButton
          label={sc.label}
          ariaLabel={sc.aria}
          extraClass="vkb-sc"
          scrollable={true}
          {disabled}
          {resetEpoch}
          onaction={sc.run}
          {ondismiss}
          {onpopchange}
          onhscrollstart={beginDrag}
          onhscrollmove={drag}
          onhscrollend={endDrag}
          onhscrollcancel={cancelDrag}
        />
      {/each}
    </div>
  </div>
</div>
