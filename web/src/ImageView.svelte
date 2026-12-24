<script lang="ts">
  // An image of the host: magnified by wheel, pinch, and double tap, and copied in part
  // while `selecting`. Then one pointer draws or adjusts the area, and two still magnify.
  import { attachAreaDrag, copyArea, GRIPS, middleArea, placement, type Area } from './image-area';
  import { isCoarsePointer } from './dom-guards';
  import { attachImageZoom, type Zoom } from './zoom';
  interface Props {
    src: string;
    title: string;
    /** A drawing has no pixels of its own: its copy is as sharp as it is shown. */
    vector: boolean;
    zoom: Zoom;
    selecting: boolean;
    onnote: (note: string) => void;
  }
  let { src, title, vector, zoom = $bindable(), selecting = $bindable(), onnote }: Props = $props();
  let node = $state<HTMLElement>(), image = $state<HTMLImageElement>();
  let frameWidth = $state(0), frameHeight = $state(0), laidWidth = $state(0), laidHeight = $state(0);
  let naturalWidth = $state(0), naturalHeight = $state(0);
  let area = $state.raw<Area | null>(null), touch = $state(isCoarsePointer()), copying = $state(false);
  const natural = $derived({ width: naturalWidth, height: naturalHeight });
  const frame = $derived({ width: frameWidth, height: frameHeight });
  const at = $derived(naturalWidth && laidWidth ? placement(frame, { width: laidWidth, height: laidHeight }, natural, zoom) : null);
  const box = $derived(area && at ? { left: at.left + area.x * at.scale, top: at.top + area.y * at.scale, width: area.width * at.scale, height: area.height * at.scale } : null);
  // Between the corners there is room for a finger only on a long side.
  const roomy = (side: number): boolean => side >= (touch ? 132 : 40);
  const grips = $derived(box ? GRIPS.filter((g) => g.length === 2 || roomy(g === 'n' || g === 's' ? box.width : box.height)) : []);
  // The corners of a small area move apart, so that it can still be held between them.
  const apart = (side: number): number => (touch ? Math.min(22, Math.max(0, (112 - side) / 2)) : 0);

  $effect(() => {
    if (!node) return;
    return attachImageZoom(node, () => zoom, (next) => { zoom = next; }, () => selecting).destroy;
  });
  $effect(() => {
    if (!node || !selecting) { area = null; return; }
    node.focus({ preventScroll: true });
    return attachAreaDrag(node, { placement: () => at, natural: () => natural, area: () => area, change: (next) => { area = next; }, begin: (finger) => { touch = finger; } });
  });
  // A mouse draws the area; a finger finds one to adjust.
  $effect(() => { if (selecting && !area && touch && at) area = middleArea(frame, at, natural); });

  async function copy(): Promise<void> {
    if (!image || !area || copying) return;
    copying = true;
    const { width, height } = area;
    try {
      await copyArea(image, area, vector && at ? at.scale * devicePixelRatio : 1);
      selecting = false;
      onnote(`Copied ${width} × ${height}`);
    } catch {
      onnote('Copy failed');
    } finally {
      copying = false;
    }
  }
  function onkeydown(e: KeyboardEvent): void {
    const c = (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.code === 'KeyC';
    if (!selecting || !area || !(c || e.key === 'Enter')) return;
    e.preventDefault();
    e.stopPropagation();
    void copy();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="file-body image" class:zoomed={zoom.scale > 1} class:selecting class:touch role="group" aria-label={title} tabindex="-1" bind:this={node} bind:clientWidth={frameWidth} bind:clientHeight={frameHeight} {onkeydown}>
  <img bind:this={image} bind:clientWidth={laidWidth} bind:clientHeight={laidHeight} bind:naturalWidth bind:naturalHeight {src} alt={title} draggable="false" style:transform={`translate(${zoom.x}px,${zoom.y}px) scale(${zoom.scale})`} />
  {#if selecting && box}
    <div class="area" data-grip="move" style:left={box.left + 'px'} style:top={box.top + 'px'} style:width={box.width + 'px'} style:height={box.height + 'px'} style:--apart-x={apart(box.width) + 'px'} style:--apart-y={apart(box.height) + 'px'}>
      {#each grips as grip (grip)}<span class="grip {grip}" data-grip={grip}></span>{/each}
    </div>
  {/if}
</div>
{#if selecting}
  <div class="file-banner area-bar">
    <span role="status">{area ? `${area.width} × ${area.height}` : 'Drag over the part to copy'}</span>
    <div class="banner-actions">
      <button type="button" onclick={() => { selecting = false; }}>Cancel</button>
      <button type="button" class="copy" disabled={!area || copying} onclick={() => { void copy(); }}>Copy</button>
    </div>
  </div>
{/if}

<style>
  .image { position:relative; outline:none; --grip:20px; --knob:10px; }
  .image.touch { --grip:48px; --knob:26px; }
  /* Room for the handles of an area that reaches the image's edge, clear of the edge of a
     phone's screen, where a drag means going back. */
  .image.selecting { cursor:crosshair; padding:calc(var(--grip) * 0.7); }
  .area { position:absolute; cursor:move; outline:1px solid var(--white); box-shadow:0 0 0 2px var(--scrim), 0 0 0 200vmax var(--scrim); }
  .grip { position:absolute; width:var(--grip); height:var(--grip); margin:calc(var(--grip) / -2); display:grid; place-items:center; }
  .grip::before { content:''; width:var(--knob); height:var(--knob); border-radius:var(--r-pill); background:var(--accent-solid); border:2px solid var(--white); box-shadow:0 1px 4px var(--shadow); box-sizing:border-box; }
  .n, .s { left:50%; cursor:ns-resize; }
  .e, .w { top:50%; cursor:ew-resize; }
  .n, .nw, .ne { top:calc(-1 * var(--apart-y)); }
  .s, .sw, .se { top:calc(100% + var(--apart-y)); }
  .w, .nw, .sw { left:calc(-1 * var(--apart-x)); }
  .e, .ne, .se { left:calc(100% + var(--apart-x)); }
  .nw, .se { cursor:nwse-resize; }
  .ne, .sw { cursor:nesw-resize; }
  .area-bar span { color:var(--fg-soft); font-variant-numeric:tabular-nums; }
  .area-bar .copy { background:var(--accent-solid); color:var(--on-solid); }
  .area-bar .copy:disabled { opacity:0.42; }
</style>
