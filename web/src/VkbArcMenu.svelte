<script lang="ts">
  import type { ArcMenuGeometry } from './vkb-arc-menu';

  interface Props {
    geo: ArcMenuGeometry;
    activeIndex: number;
    outOfTrack: boolean;
  }

  let { geo, activeIndex, outOfTrack }: Props = $props();
</script>

<!-- Labels float over the terminal, so the menu keeps the terminal's theme. -->
<div data-theme="terminal" class="vkb-arc-overlay" class:cancelled={outOfTrack} aria-hidden="true">
  {#each geo.items as entry (entry.item.id)}
    {@const selected = !outOfTrack && activeIndex === entry.index}
    <div
      class="vkb-arc-node-wrap"
      style:left={`${entry.x}px`}
      style:top={`${entry.y}px`}
      style:--i={entry.index}
      style:--from-x={`${(geo.start.x - entry.x) * 0.45}px`}
      style:--from-y={`${(geo.start.y - entry.y) * 0.45}px`}
    >
      <div class="vkb-arc-node" class:selected style:--icon-rot={`${entry.labelDeg.toFixed(2)}deg`}>
        {#if entry.item.id === 'voice'}
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
            <rect x="9" y="2" width="6" height="12" rx="3" />
            <path d="M5 10a7 7 0 0 0 14 0" />
            <path d="M12 17v5" />
            <path d="M8 22h8" />
          </svg>
        {:else if entry.item.id === 'settings'}
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="3" />
            <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
          </svg>
        {:else if entry.item.id === 'files'}
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
          </svg>
        {:else}
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 12a9 9 0 1 1-2.64-6.36" />
            <path d="M21 3v6h-6" />
          </svg>
        {/if}
      </div>
    </div>
    <span
      class="vkb-arc-label"
      class:selected
      class:align-right={entry.labelAlign === 'right'}
      style:left={`${entry.labelX}px`}
      style:top={`${entry.labelY}px`}
      style:--i={entry.index}
      style:--label-rot={`${entry.labelDeg.toFixed(2)}deg`}
      style:--from-x={`${(entry.x - entry.labelX) * 0.45}px`}
      style:--from-y={`${(entry.y - entry.labelY) * 0.45}px`}
    >{entry.item.label}</span>
  {/each}
</div>

<style>
  .vkb-arc-overlay {
    position: fixed;
    inset: 0;
    z-index: 170;
    pointer-events: none;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
    transition: opacity var(--state) ease;
  }
  .vkb-arc-overlay.cancelled {
    opacity: 0.25;
  }
  .vkb-arc-node-wrap {
    position: fixed;
    animation: vkb-arc-node-in var(--move) var(--glide) calc(var(--i, 0) * 32ms) both;
  }
  .vkb-arc-node {
    width: 42px;
    height: 42px;
    border-radius: 50%;
    transform: translate(-50%, -50%) scale(1);
    display: flex;
    align-items: center;
    justify-content: center;
    background: oklch(from var(--line) l c h / 0.94);
    color: var(--fg-muted);
    box-shadow:
      0 4px 14px var(--shadow),
      inset 0 0 0 1px oklch(from var(--line-strong) l c h / 0.7);
    transition:
      transform var(--press) ease,
      background-color var(--press) ease,
      color var(--press) ease,
      box-shadow var(--press) ease;
  }
  .vkb-arc-node svg {
    transform: rotate(var(--icon-rot, 0deg));
  }
  .vkb-arc-node.selected {
    transform: translate(-50%, -50%) scale(1.18);
    background: var(--accent-solid);
    color: var(--on-solid);
    box-shadow:
      0 6px 18px var(--shadow),
      inset 0 0 0 1px var(--accent-ink);
  }
  .vkb-arc-label {
    position: fixed;
    --label-x: 0%;
    transform-origin: left center;
    transform: translate(var(--label-x), -50%) rotate(var(--label-rot, 0deg));
    color: var(--fg-muted);
    font-family: var(--mono);
    font-weight: 600;
    font-size: calc(12px * var(--ui-scale, 1));
    line-height: 1.2;
    white-space: nowrap;
    padding: 1px 5px;
    border-radius: var(--r-mark);
    background: oklch(from var(--ground) l c h / 0.8);
    animation: vkb-arc-label-in var(--move) var(--glide) calc(var(--i, 0) * 32ms + 30ms) both;
    transition: color var(--press) ease;
  }
  .vkb-arc-label.align-right {
    --label-x: -100%;
    transform-origin: right center;
  }
  .vkb-arc-label.selected {
    color: var(--accent-fg);
  }
  @keyframes vkb-arc-node-in {
    from {
      opacity: 0;
      transform: translate(var(--from-x, 0px), var(--from-y, 0px)) scale(0.55);
    }
    to {
      opacity: 1;
      transform: translate(0px, 0px) scale(1);
    }
  }
  @keyframes vkb-arc-label-in {
    from {
      opacity: 0;
      transform: translate(calc(var(--label-x) + var(--from-x, 0px)), calc(-50% + var(--from-y, 0px)))
        rotate(var(--label-rot, 0deg)) scale(0.86);
    }
    to {
      opacity: 1;
      transform: translate(var(--label-x), -50%) rotate(var(--label-rot, 0deg)) scale(1);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .vkb-arc-node-wrap,
    .vkb-arc-label {
      animation: none;
    }
  }
</style>
