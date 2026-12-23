<script lang="ts">
  import { base } from './format';
  import type { Session } from './protocol';

  export interface RailPeek {
    key: string;
    session: Session;
    live: boolean;
    selected: boolean;
    request: string;
    response: string;
    top: number;
    left: number;
    height: number;
  }

  interface Props {
    peek: RailPeek | null;
  }

  let { peek }: Props = $props();

  function portal(node: HTMLElement): { destroy: () => void } {
    document.body.appendChild(node);
    return { destroy() { node.remove(); } };
  }
</script>

{#if peek}
  <div
    use:portal
    class="rail-peek {peek.live ? peek.session.state : 'stale'}"
    class:sel={peek.selected}
    class:ind-unseen={peek.live && peek.session.unseen}
    style:top={`${peek.top}px`}
    style:left={`${peek.left}px`}
    style:--peek-left={`${peek.left}px`}
    style:height={`${peek.height}px`}
    role="status"
    aria-live="polite"
  >
    <span class="peek-main">
      <span class="peek-proj">{base(peek.session.cwd)}</span>
      <span class="peek-br">{peek.session.branch}</span>
    </span>
    <span class="peek-msgs">
      <span class="peek-req">{peek.request}</span>
      <span class="peek-res">{peek.response}</span>
    </span>
  </div>
{/if}

<style>
  .rail-peek {
    position: fixed;
    width: min(420px, calc(100vw - var(--peek-left, 40px) - 6px));
    z-index: 260;
    pointer-events: none;
    display: grid;
    grid-template-columns: minmax(76px, 0.36fr) minmax(0, 0.64fr);
    grid-template-rows: calc(14px * var(--ui-scale, 1)) calc(14px * var(--ui-scale, 1));
    align-items: center;
    align-content: center;
    gap: 0 10px;
    padding: 6px 10px 6px 8px;
    box-sizing: border-box;
    border: 1px solid var(--line-strong);
    border-left: 0;
    border-radius: 0 var(--r-panel) var(--r-panel) 0;
    background: oklch(from var(--row) l c h / 0.97);
    color: var(--fg);
    font-family: var(--mono);
    box-shadow: 6px 6px 20px var(--shadow);
    transform-origin: left center;
    animation: rail-peek-in var(--state) var(--glide) both;
  }
  .rail-peek.sel {
    background: oklch(from var(--accent-wash) l c h / 0.98);
  }
  .rail-peek.needs_you {
    background: var(--need-bg);
  }
  .peek-main,
  .peek-msgs {
    display: grid;
    grid-row: 1 / 3;
    grid-template-rows: subgrid;
    min-width: 0;
    align-items: center;
  }
  .peek-proj,
  .peek-br,
  .peek-req,
  .peek-res {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .peek-proj,
  .peek-br,
  .peek-req,
  .peek-res {
    font-size: calc(10px * var(--ui-scale, 1));
    line-height: calc(14px * var(--ui-scale, 1));
  }
  .peek-proj {
    color: var(--fg);
  }
  .peek-br,
  .peek-req,
  .peek-res {
    color: var(--dim);
  }
  .peek-req {
    color: var(--fg);
  }
  .rail-peek.ind-unseen .peek-proj {
    color: var(--ind-check-fg);
  }
  .rail-peek.ind-unseen .peek-br,
  .rail-peek.ind-unseen .peek-req {
    color: var(--ind-check-dim);
  }
  .rail-peek.ind-unseen .peek-res {
    color: var(--ind-check-fg);
  }
  .rail-peek.needs_you:not(.ind-unseen) .peek-res {
    color: var(--need);
  }
  @keyframes rail-peek-in {
    from {
      opacity: 0;
      transform: scaleX(0.92);
    }
    to {
      opacity: 1;
      transform: scaleX(1);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .rail-peek {
      animation: none;
    }
  }
</style>
