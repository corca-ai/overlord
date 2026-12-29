<script lang="ts">
  import { untrack } from 'svelte';
  import type { ModKey } from './mod-key.svelte.ts';
  import { keepSettled, PageRow } from './page-row.svelte.ts';
  import type { Typist } from './typist.svelte.ts';
  import { NUM_ROW } from './vkb-char';
  import { middleDragAxis } from './vkb-gesture';
  import VkbKey from './VkbKey.svelte';
  import VkbModButton from './VkbModButton.svelte';

  interface Props {
    typist: Typist;
    disabled: boolean;
    ready: boolean;
    oncopy: () => void;
    onpaste: () => void;
  }
  interface Shortcut {
    label: string;
    aria: string;
    icon?: 'copy' | 'paste';
    key: ModKey;
  }
  interface MidScroll {
    id: number;
    startX: number;
    startY: number;
    startSnap: number;
    axis: 'pending' | 'horizontal' | 'down';
  }
  let { typist, disabled, ready, oncopy, onpaste }: Props = $props();

  let midBox = $state<HTMLDivElement>();
  let midTrack = $state<HTMLDivElement>();
  // The digits are in the middle.
  const row = new PageRow(1);
  row.stops = () => {
    const last = midBox && midTrack ? Math.max(0, midTrack.offsetWidth - midBox.clientWidth) : 0;
    return [0, Math.round(last / 2), last];
  };
  const act = (run: () => void): ModKey => untrack(() => typist).modKey({ press: () => { typist.before(run); }, pager: row });
  const shortcut = (label: string, aria: string, key: string): Shortcut =>
    ({ label, aria, key: act(() => typist.out.key(key)) });
  untrack(() => { typist.chars.pagers.num = row; });

  const LEFT_SHORTCUTS: readonly Shortcut[] = [
    { label: 'copy', aria: 'Copy terminal text', icon: 'copy', key: act(() => { oncopy(); }) },
    { label: 'paste', aria: 'Paste clipboard', icon: 'paste', key: act(() => { onpaste(); }) },
    shortcut('^A', 'Ctrl+A', 'C-a'),
    shortcut('^E', 'Ctrl+E', 'C-e'),
    shortcut('^U', 'Ctrl+U', 'C-u'),
    shortcut('^K', 'Ctrl+K', 'C-k'),
    shortcut('^W', 'Ctrl+W', 'C-w'),
    shortcut('^Y', 'Ctrl+Y', 'C-y'),
    shortcut('Del', 'Delete', 'DC'),
    shortcut('^J', 'Ctrl+J', 'C-j'),
  ];
  const RIGHT_SHORTCUTS: readonly Shortcut[] = [
    shortcut('^C', 'Ctrl+C', 'C-c'),
    shortcut('^D', 'Ctrl+D', 'C-d'),
    shortcut('^Z', 'Ctrl+Z', 'C-z'),
    shortcut('^L', 'Ctrl+L', 'C-l'),
    shortcut('^R', 'Ctrl+R', 'C-r'),
    shortcut('^G', 'Ctrl+G', 'C-g'),
    shortcut('^B', 'Ctrl+B', 'C-b'),
    shortcut('^O', 'Ctrl+O', 'C-o'),
    shortcut('Pg↑', 'Page Up', 'PPage'),
    shortcut('Pg↓', 'Page Down', 'NPage'),
  ];
  let midScroll: MidScroll | null = null;

  $effect(() => keepSettled(row, () => midBox));
  // Hidden behind the emoji it had no width to go by.
  $effect(() => { void typist.mode; requestAnimationFrame(row.settle); });
  $effect(() => { if (disabled) midScroll = null; });

  function midDown(e: PointerEvent): void {
    e.preventDefault();
    if (disabled || typist.popupOpen) return;
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    midScroll = { id: e.pointerId, startX: e.clientX, startY: e.clientY, startSnap: row.page, axis: 'pending' };
  }

  function midMove(e: PointerEvent): void {
    if (!midScroll || midScroll.id !== e.pointerId) return;
    e.preventDefault();
    const dx = e.clientX - midScroll.startX;
    const dy = e.clientY - midScroll.startY;
    if (midScroll.axis === 'pending') {
      const next = middleDragAxis(dx, dy);
      if (next === 'down') { midScroll.axis = 'down'; typist.dismiss(); return; }
      if (next === 'horizontal') { midScroll.axis = 'horizontal'; row.begin(); }
    }
    if (midScroll.axis === 'horizontal') row.drag(midScroll.startSnap, dx);
  }

  function midUp(e: PointerEvent): void {
    if (!midScroll || midScroll.id !== e.pointerId) return;
    e.preventDefault();
    const s = midScroll;
    midScroll = null;
    if (s.axis === 'horizontal') row.end(s.startSnap, e.clientX - s.startX);
  }

  function midCancel(e: PointerEvent): void {
    if (midScroll?.id !== e.pointerId) return;
    const wasHoriz = midScroll.axis === 'horizontal';
    midScroll = null;
    if (wasHoriz) row.cancel();
  }
</script>

<div
  class="vkb-mid"
  class:vkb-hidden={typist.mode === 'emoji'}
  role="group"
  aria-label="Number and shortcut row"
  bind:this={midBox}
  onpointerdown={midDown}
  onpointermove={midMove}
  onpointerup={midUp}
  onpointercancel={midCancel}
  onlostpointercapture={midCancel}
>
  <div class="vkb-num-track" bind:this={midTrack} class:dragging={row.dragging || !ready} style:transform={`translateX(${-row.x}px)`}>
    <div class="vkb-row vkb-num-page">
      {#each LEFT_SHORTCUTS as sc (sc.aria)}
        <VkbModButton key={sc.key} label={sc.label} ariaLabel={sc.aria} extraClass="vkb-sc" icon={sc.icon} {disabled} />
      {/each}
    </div>
    <div class="vkb-row vkb-num-page vkb-num-main">
      {#each NUM_ROW as key, i (key.label + i)}
        <VkbKey id={`n-${i}`} keySpec={key} scrollTarget="num" extraClass="vkb-num-key" chars={typist.chars} {disabled} />
      {/each}
    </div>
    <div class="vkb-row vkb-num-page">
      {#each RIGHT_SHORTCUTS as sc (sc.aria)}
        <VkbModButton key={sc.key} label={sc.label} ariaLabel={sc.aria} extraClass="vkb-sc" icon={sc.icon} {disabled} />
      {/each}
    </div>
  </div>
</div>
