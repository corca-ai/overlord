<script lang="ts">
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { untrack } from 'svelte';
  import type { RecentLink } from './protocol';

  interface Props {
    links: readonly RecentLink[];
    aboveVkb?: boolean;
    onopenfile: (path: string) => void;
  }

  let { links, aboveVkb = false, onopenfile }: Props = $props();

  let railEl = $state<HTMLDivElement | null>(null);
  let freshKeys = $state<Set<string>>(new Set());
  let initialized = false;
  let prevKeys = new Set<string>();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();

  const itemKey = (item: RecentLink): string => `${item.kind}:${item.target}`;

  function markFresh(keys: readonly string[]): void {
    const next = new Set(freshKeys);
    for (const k of keys) {
      next.add(k);
      const prev = timers.get(k);
      if (prev) clearTimeout(prev);
      timers.set(
        k,
        setTimeout(() => {
          timers.delete(k);
          const updated = new Set(freshKeys);
          updated.delete(k);
          freshKeys = updated;
        }, 2600),
      );
    }
    freshKeys = next;
  }

  $effect(() => {
    const current = links.map(itemKey);
    untrack(() => {
      if (!initialized) {
        initialized = true;
        prevKeys = new Set(current);
        return;
      }
      const added = current.filter((k) => !prevKeys.has(k));
      prevKeys = new Set(current);
      if (added.length > 0) {
        markFresh(added);
        if (railEl && railEl.scrollLeft > 0) railEl.scrollTo({ left: 0, behavior: 'smooth' });
      }
    });
  });

  $effect(() => () => {
    for (const t of timers.values()) clearTimeout(t);
    timers.clear();
  });

  function baseName(path: string): string {
    const clean = path.replace(/\/+$/, '');
    const idx = clean.lastIndexOf('/');
    return idx >= 0 ? clean.slice(idx + 1) : clean;
  }

  function parentAndBase(path: string): string {
    const clean = path.replace(/\/+$/, '');
    const parts = clean.split('/').filter(Boolean);
    return parts.length >= 2 ? `${parts.at(-2)}/${parts.at(-1)}` : clean;
  }

  const dupBases = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const item of links) {
      if (item.kind !== 'file') continue;
      const b = baseName(item.target);
      counts.set(b, (counts.get(b) ?? 0) + 1);
    }
    return counts;
  });

  function formatLabel(item: RecentLink): string {
    if (item.kind === 'file') {
      const b = baseName(item.target);
      return (dupBases.get(b) ?? 0) > 1 ? parentAndBase(item.target) : b;
    }
    try {
      const u = new URL(item.target);
      const host = u.hostname.replace(/^www\./, '');
      const path = u.pathname === '/' ? '' : u.pathname;
      const full = host + path;
      if (full.length <= 30) return full;
      const segs = path.split('/').filter(Boolean);
      return segs.length >= 2 ? `${host}/…/${segs.at(-2)}/${segs.at(-1)}` : full;
    } catch {
      return item.target;
    }
  }

  function activate(item: RecentLink): void {
    if (item.kind === 'file') {
      onopenfile(item.target);
    } else {
      window.open(item.target, '_blank', 'noopener,noreferrer');
    }
  }
</script>

{#if links.length > 0}
  <div
    bind:this={railEl}
    class="recent-links-rail"
    class:above-vkb={aboveVkb}
    role="region"
    aria-label="Recent files and links"
    ontouchstart={(e) => {
      e.stopPropagation();
    }}
    onpointerdown={(e) => {
      e.stopPropagation();
    }}
  >
    {#each links as item (itemKey(item))}
      <button
        type="button"
        class="recent-link-chip"
        class:is-url={item.kind === 'url'}
        class:is-current={item.currentTurn === true}
        class:is-fresh={freshKeys.has(itemKey(item))}
        animate:flip={{ duration: 240, easing: cubicOut }}
        title={item.target}
        onclick={() => {
          activate(item);
        }}
      >
        {#if item.kind === 'file'}
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M4 2.5h5l3 3v8H4zM9 2.5v3h3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" />
          </svg>
        {:else}
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M6.5 9.5 12 4m-3.5 0H12v3.5M10.5 9.5v2.5a1 1 0 0 1-1 1h-5.5a1 1 0 0 1-1-1V6.5a1 1 0 0 1 1-1H6.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
        {/if}
        <span>{formatLabel(item)}</span>
      </button>
    {/each}
  </div>
{/if}

<style>
  .recent-links-rail {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
    -webkit-overflow-scrolling: touch;
    touch-action: pan-x;
    background: var(--bg);
  }
  .recent-links-rail.above-vkb {
    padding-bottom: 0;
  }
  .recent-links-rail::-webkit-scrollbar {
    display: none;
  }
  .recent-link-chip {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 22px;
    max-width: 185px;
    padding: 0 8px;
    border: 1px solid oklch(1 0 0 / 0.11);
    border-radius: 999px;
    background: oklch(0.23 0.01 250);
    color: oklch(0.84 0.01 250);
    font:
      500 11.5px / 1 -apple-system,
      system-ui,
      sans-serif;
    white-space: nowrap;
    cursor: pointer;
    user-select: none;
    -webkit-user-select: none;
    transition:
      background 300ms ease,
      border-color 300ms ease,
      color 300ms ease;
  }
  .recent-link-chip.is-url {
    max-width: 210px;
  }
  .recent-link-chip.is-current {
    background: oklch(0.66 0.24 256 / 0.14);
    border-color: oklch(0.66 0.24 256 / 0.42);
    color: oklch(0.9 0.04 256);
  }
  .recent-link-chip.is-fresh {
    animation:
      chip-slide-in 240ms cubic-bezier(0.22, 1, 0.36, 1) both,
      chip-cool 2.4s ease-out both;
  }
  .recent-link-chip.is-current.is-fresh {
    animation:
      chip-slide-in 240ms cubic-bezier(0.22, 1, 0.36, 1) both,
      chip-cool-current 2.4s ease-out both;
  }
  @keyframes chip-slide-in {
    from {
      opacity: 0;
      transform: translateX(-18px);
    }
    to {
      opacity: 1;
      transform: translateX(0);
    }
  }
  @keyframes chip-cool {
    0%,
    18% {
      background: oklch(0.66 0.24 256 / 0.42);
      border-color: var(--ind-check);
      color: oklch(0.97 0.015 256);
    }
    100% {
      background: oklch(0.23 0.01 250);
      border-color: oklch(1 0 0 / 0.11);
      color: oklch(0.84 0.01 250);
    }
  }
  @keyframes chip-cool-current {
    0%,
    18% {
      background: oklch(0.66 0.24 256 / 0.42);
      border-color: var(--ind-check);
      color: oklch(0.97 0.015 256);
    }
    100% {
      background: oklch(0.66 0.24 256 / 0.14);
      border-color: oklch(0.66 0.24 256 / 0.42);
      color: oklch(0.9 0.04 256);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .recent-link-chip.is-fresh,
    .recent-link-chip.is-current.is-fresh {
      animation: none;
    }
  }
  .recent-link-chip:active {
    background: oklch(0.29 0.015 250);
  }
  .recent-link-chip svg {
    flex: none;
    width: 12px;
    height: 12px;
    opacity: 0.78;
  }
  .recent-link-chip span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
