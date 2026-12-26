<script lang="ts">
  import { onMount } from 'svelte';
  import { isCoarsePointer, onEscapeCapture, returnFocus } from './dom-guards';
  import { portalToBody } from './chip-drag';
  import { clampMenuPosition, type RailLink } from './recent-links';

  interface Props {
    item: RailLink;
    x: number;
    y: number;
    oninsert: (item: RailLink) => void;
    ontogglepin: (item: RailLink) => void;
    onclose: () => void;
  }

  let { item, x, y, oninsert, ontogglepin, onclose }: Props = $props();
  let copied = $state<'' | 'done' | 'failed'>('');
  let menu = $state<HTMLDivElement>();
  let copyTimer: ReturnType<typeof setTimeout> | undefined;

  const pos = $derived(
    clampMenuPosition(
      x,
      y,
      typeof window === 'undefined' ? 390 : window.innerWidth,
      typeof window === 'undefined' ? 844 : window.innerHeight,
    ),
  );

  async function copyPath(): Promise<void> {
    let ok = true;
    try {
      await navigator.clipboard.writeText(item.target);
    } catch {
      ok = false;
    }
    copied = ok ? 'done' : 'failed';
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copied = '';
      if (ok) onclose();
    }, ok ? 650 : 1600);
  }

  function onArrow(e: KeyboardEvent): void {
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!step || !menu) return;
    e.preventDefault();
    const items = [...menu.querySelectorAll<HTMLElement>('[role=menuitem]')];
    const at = items.findIndex((el) => el === document.activeElement);
    items.at(at < 0 && step < 0 ? -1 : (at + step) % items.length)?.focus();
  }

  onMount(() => {
    const giveBack = returnFocus();
    if (!isCoarsePointer()) menu?.focus({ preventScroll: true });
    const outside = (e: Event): void => {
      if (!(e.target instanceof Element && e.target.closest('.chip-ctx-menu'))) onclose();
    };
    const stopEsc = onEscapeCapture((e) => {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    });
    document.addEventListener('pointerdown', outside, true);
    return () => {
      clearTimeout(copyTimer);
      document.removeEventListener('pointerdown', outside, true);
      stopEsc();
      giveBack();
    };
  });
</script>

<div
  class="chip-ctx-menu"
  role="menu"
  aria-label="Chip actions"
  tabindex="-1"
  bind:this={menu}
  onkeydown={onArrow}
  use:portalToBody
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  onpointerdown={(e) => {
    e.preventDefault();
    e.stopPropagation();
  }}
>
  <div class="chip-ctx-path" title={item.target}>{item.target}</div>
  <button type="button" role="menuitem" onclick={() => { void copyPath(); }}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.3" />
      <path d="M3.5 10.5H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1h6.5a1 1 0 0 1 1 1v.5" fill="none" stroke="currentColor" stroke-width="1.3" />
    </svg>
    <span>{copied === 'done' ? 'Copied' : copied === 'failed' ? 'Copy failed' : item.kind === 'url' ? 'Copy URL' : 'Copy path'}</span>
  </button>
  <button type="button" role="menuitem" onclick={() => { oninsert(item); onclose(); }}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path d="M2.5 4.5 6 8l-3.5 3.5M7.5 11.5h6" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
    <span>Insert into terminal</span>
  </button>
  <button type="button" role="menuitem" onclick={() => { ontogglepin(item); onclose(); }}>
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M5.5 2.5h5l-.8 3.6 1.8 1.9v1H8.6v4.5l-.6.7-.6-.7V9H4.5V8l1.8-1.9z"
        fill={item.pinned ? 'currentColor' : 'none'}
        stroke="currentColor"
        stroke-width="1.2"
        stroke-linejoin="round"
      />
    </svg>
    <span>{item.pinned ? 'Unpin' : 'Pin'}</span>
  </button>
</div>

<style>
  .chip-ctx-menu {
    position: fixed;
    width: 204px;
    z-index: 60;
    display: flex;
    flex-direction: column;
    padding: 4px;
    border-radius: var(--r-panel);
    border: 1px solid var(--veil);
    background: oklch(from var(--bg) l c h / 0.97);
    box-shadow: 0 10px 28px var(--shadow);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
  }
  .chip-ctx-path {
    padding: 5px 8px 6px;
    border-bottom: 1px solid var(--veil-soft);
    margin-bottom: 3px;
    color: var(--dim);
    font-family: var(--mono);
    font-size: 10.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .chip-ctx-menu button {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 7px 8px;
    border-radius: var(--r-control);
    background: transparent;
    color: var(--fg);
    font-family: -apple-system, system-ui, sans-serif;
    font-size: 12.5px;
    text-align: left;
  }
  .chip-ctx-menu button:hover,
  .chip-ctx-menu button:active {
    background: oklch(from var(--ind-check) l c h / 0.16);
  }
  .chip-ctx-menu svg {
    flex: none;
    width: 14px;
    height: 14px;
    color: var(--dim);
  }
  @media (pointer: coarse) {
    .chip-ctx-menu button {
      min-height: 40px;
      font-size: 13.5px;
    }
  }
</style>
