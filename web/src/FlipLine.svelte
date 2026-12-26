<script lang="ts">
  import { observeTickerBox } from './flip-observers';
  import { prefersReducedMotion } from './dom-guards';

  interface Props {
    text: string;
    title?: string;
    class?: string;
    ticker?: boolean;
  }

  const TICKER_GAP_EM = 5;
  const TICKER_PX_PER_SEC = 24;
  // 0%..22% holds at rest before scrolling across 22%..100% (pure CSS infinite loop, zero JS timers).
  const SCROLL_FRACTION = 0.78;

  let { text, title = '', class: className = '', ticker = false }: Props = $props();
  let current = $state('');
  let prev = $state<string | null>(null);
  let flipKey = $state(0);
  let duration = $state(750);
  let cooling = $state(false);
  let overflows = $state(false);
  let visible = $state(true);
  let tickerMs = $state(0);
  let rootEl = $state<HTMLSpanElement>();
  let staticEl = $state<HTMLSpanElement>();
  let measureEl = $state<HTMLSpanElement>();
  let initialized = false;
  let flipTimer: ReturnType<typeof setTimeout> | undefined;

  let cachedFor = '', cachedTextW = 0, cachedGapPx = 0;

  function measure(knownWidth?: number): void {
    if (!ticker || !visible || !staticEl || !measureEl || prefersReducedMotion()) {
      overflows = false;
      return;
    }
    const boxW = knownWidth ?? staticEl.clientWidth;
    if (boxW <= 0) {
      overflows = false;
      return;
    }
    const fontSize = getComputedStyle(staticEl).fontSize, measured = `${fontSize} ${current}`;
    if (cachedFor !== measured || cachedTextW <= 0) {
      cachedFor = measured;
      cachedTextW = measureEl.getBoundingClientRect().width;
      cachedGapPx = (parseFloat(fontSize) || 11) * TICKER_GAP_EM;
    }
    if (cachedTextW > boxW + 1) {
      const scrollMs = Math.max(1500, Math.round(((cachedTextW + cachedGapPx) / TICKER_PX_PER_SEC) * 1000));
      tickerMs = Math.round(scrollMs / SCROLL_FRACTION);
      overflows = true;
    } else {
      overflows = false;
    }
  }

  const scrolling = $derived(ticker && prev === null && overflows);

  $effect(() => {
    const next = text;
    if (!initialized) {
      initialized = true;
      current = next;
      return;
    }
    if (next === current) return;
    if (prefersReducedMotion()) {
      prev = null;
      cooling = false;
      current = next;
      overflows = false;
      return;
    }
    const ms = prev !== null ? 260 : 750;
    duration = ms;
    prev = current;
    current = next;
    cooling = false;
    overflows = false;
    flipKey += 1;
    clearTimeout(flipTimer);
    flipTimer = setTimeout(() => {
      prev = null;
      cooling = true;
      if (ticker) queueMicrotask(measure);
    }, ms);
  });

  $effect(() => {
    if (!ticker || !rootEl) return;
    return observeTickerBox(
      rootEl,
      (width) => {
        if (prev === null) measure(width);
      },
      (nextVisible) => {
        const becameVisible = nextVisible && !visible;
        visible = nextVisible;
        if (becameVisible && prev === null) measure();
      },
    );
  });

  $effect(() => () => {
    clearTimeout(flipTimer);
  });
</script>

<span class="flip-line {className}" {title} bind:this={rootEl}>
  {#if prev !== null}
    {#key flipKey}
      <span class="flip-stage" style:--flip-ms={`${duration}ms`} aria-hidden="true">
        <span class="flip-face flip-out">{prev}</span>
        <span class="flip-face flip-in fresh">{current}</span>
      </span>
    {/key}
    <span class="sr-only">{current}</span>
  {:else}
    <span class="flip-static" class:cooling class:scrolling class:paused={!visible} style:--ticker-ms={`${tickerMs}ms`} bind:this={staticEl}>
      <span
        class="ticker-track"
        class:scrolling
        class:paused={!visible}
      >
        <span class="ticker-item" bind:this={measureEl}>{current}</span>
        {#if scrolling}
          <span class="ticker-gap" aria-hidden="true"></span>
          <span class="ticker-item" aria-hidden="true">{current}</span>
          <span class="ticker-gap" aria-hidden="true"></span>
        {/if}
      </span>
    </span>
  {/if}
</span>

<style>
  .flip-line {
    --line-h: calc(14px * var(--ui-scale, 1));
    position: relative;
    display: block;
    min-width: 0;
    height: var(--line-h);
    line-height: var(--line-h);
    overflow: hidden;
    contain: layout style;
    perspective: 260px;
  }
  .flip-static,
  .flip-face {
    position: relative;
    display: block;
    width: 100%;
    height: var(--line-h);
    line-height: var(--line-h);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: clip;
    -webkit-mask-image: linear-gradient(to right, var(--black) calc(100% - 8px), transparent);
    mask-image: linear-gradient(to right, var(--black) calc(100% - 8px), transparent);
  }
  .flip-static.cooling {
    animation: fresh-cool 250ms ease-out;
  }
  .flip-static.scrolling::before {
    content: '';
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 10px;
    z-index: 2;
    pointer-events: none;
    background: linear-gradient(to right, var(--row-bg, var(--bg)), transparent);
    opacity: 0;
    animation: ticker-left-fade var(--ticker-ms, 12000ms) linear infinite;
  }
  .flip-static.scrolling.paused::before {
    animation-play-state: paused;
  }
  .ticker-track {
    display: inline-flex;
    height: var(--line-h);
    line-height: var(--line-h);
    width: max-content;
    vertical-align: top;
  }
  .ticker-track.scrolling {
    will-change: transform;
    animation: ticker-scroll var(--ticker-ms, 12000ms) linear infinite;
  }
  .ticker-track.paused {
    will-change: auto;
    animation-play-state: paused;
  }
  .ticker-item {
    flex: 0 0 auto;
    white-space: nowrap;
  }
  .ticker-gap {
    flex: 0 0 5em;
    width: 5em;
  }
  @keyframes ticker-scroll {
    0%,
    22% {
      transform: translate3d(0, 0, 0);
    }
    100% {
      transform: translate3d(-50%, 0, 0);
    }
  }
  @keyframes ticker-left-fade {
    0%,
    22% {
      opacity: 0;
    }
    26%,
    96% {
      opacity: 1;
    }
    100% {
      opacity: 0;
    }
  }
  @keyframes fresh-cool {
    from {
      color: var(--fg-soft);
    }
    to {
      color: inherit;
    }
  }
  .fresh {
    color: var(--fg-soft);
  }
  .flip-stage {
    position: relative;
    display: block;
    width: 100%;
    height: var(--line-h);
    transform-style: preserve-3d;
  }
  .flip-face {
    position: absolute;
    inset: 0;
    backface-visibility: hidden;
    -webkit-backface-visibility: hidden;
    transform-origin: 50% 50% -7px;
  }
  .flip-out {
    animation: board-out var(--flip-ms, 750ms) cubic-bezier(0.32, 0.72, 0, 1) forwards;
  }
  .flip-in {
    animation: board-in var(--flip-ms, 750ms) cubic-bezier(0.22, 1, 0.36, 1) forwards;
  }
  @keyframes board-out {
    0% {
      transform: rotateX(0deg);
      opacity: 1;
    }
    100% {
      transform: rotateX(90deg);
      opacity: 0.15;
    }
  }
  @keyframes board-in {
    0% {
      transform: rotateX(-90deg);
      opacity: 0.2;
    }
    100% {
      transform: rotateX(0deg);
      opacity: 1;
    }
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    .ticker-track.scrolling,
    .flip-static.scrolling::before,
    .flip-static.cooling,
    .flip-out,
    .flip-in {
      animation: none;
    }
  }
</style>
