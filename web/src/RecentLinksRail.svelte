<script lang="ts">
  import { MOVE_MS } from './swipe-motion';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { untrack } from 'svelte';
  import type { RecentLink } from './protocol';
  import ChipContextMenu from './ChipContextMenu.svelte';
  import RecentLinksMenu from './RecentLinksMenu.svelte';
  import { createChipGesture, portalToBody, type DragVisual } from './chip-drag';
  import {
    countDuplicateBases,
    formatChipLabel,
    formatInsertedTarget,
    itemKey,
    loadPinnedLinks,
    mergeRailLinks,
    savePinnedLinks,
    togglePinnedLink,
    watchPinnedLinks,
    type RailLink,
  } from './recent-links';

  interface Props {
    links: readonly RecentLink[];
    scopeKey?: string;
    aboveVkb?: boolean;
    /** Its terminal is kept behind another one. */
    parked?: boolean;
    onfiles: () => void;
    /** `chip`: what was pressed, if it was one of the row. */
    onopenfile: (path: string, chip?: HTMLElement) => void;
    oninserttext?: (text: string) => void;
  }

  let { links, scopeKey = '', aboveVkb = false, parked = false, onfiles, onopenfile, oninserttext }: Props = $props();

  let railEl = $state<HTMLDivElement | null>(null);
  let freshKeys = $state<Set<string>>(new Set());
  let pinnedLinks = $state<RecentLink[]>(untrack(() => loadPinnedLinks(scopeKey)));
  let menuOpen = $state(false);
  let dragVisual = $state<DragVisual | null>(null);
  let ctxMenu = $state<{ item: RailLink; x: number; y: number } | null>(null);
  let initialized = false;
  let prevKeys = new Set<string>();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();

  // The same list stays the same object, so that chips are not placed anew for nothing.
  let shownLinks: RailLink[] = [];
  const mergedLinks = $derived.by(() => {
    const next = mergeRailLinks(pinnedLinks, links);
    if (JSON.stringify(next) !== JSON.stringify(shownLinks)) shownLinks = next;
    return shownLinks;
  });
  const dupBases = $derived(countDuplicateBases(mergedLinks));

  function insertItem(item: RecentLink): void {
    oninserttext?.(formatInsertedTarget(item.target));
  }

  const gesture = createChipGesture({
    onDragChange: (next) => {
      dragVisual = next;
    },
    onDrop: (item) => {
      insertItem(item);
    },
    onLongPress: (item, x, y) => {
      menuOpen = false;
      ctxMenu = { item, x, y };
    },
  });

  $effect(() => {
    const scope = scopeKey;
    pinnedLinks = loadPinnedLinks(scope);
    menuOpen = false;
    ctxMenu = null;
  });

  // The menu of a chip is a child of the page, and would lie over the next terminal.
  $effect(() => {
    if (!parked) return;
    menuOpen = false;
    ctxMenu = null;
  });

  /** A chip glides to its new place in the row, but not when it was its terminal that moved. */
  function glide(node: Element, places: { from: DOMRect; to: DOMRect }): ReturnType<typeof flip> {
    const turning = node.closest<HTMLElement>('#detail')?.style.transform;
    return turning ? { duration: 0 } : flip(node, places, { duration: MOVE_MS, easing: cubicOut });
  }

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
    gesture.destroy();
    for (const t of timers.values()) clearTimeout(t);
    timers.clear();
  });

  // Terminals of one folder share their pins, and several of them are kept open.
  $effect(() => {
    const scope = scopeKey;
    return watchPinnedLinks(() => {
      pinnedLinks = loadPinnedLinks(scope);
    });
  });

  function togglePin(item: RecentLink): void {
    const next = togglePinnedLink(scopeKey ? loadPinnedLinks(scopeKey) : pinnedLinks, item);
    pinnedLinks = next;
    savePinnedLinks(scopeKey, next);
  }

  function activate(item: RecentLink, chip?: HTMLElement): void {
    if (item.kind === 'file') {
      onopenfile(item.target, chip);
    } else {
      window.open(item.target, '_blank', 'noopener,noreferrer');
    }
  }
</script>

<div
  class="recent-links-wrap"
  role="region"
  aria-label="Recent files and links"
  ontouchstart={(e) => {
    e.stopPropagation();
  }}
  onpointerdown={(e) => {
    e.stopPropagation();
  }}
>
  {#if menuOpen}
    <RecentLinksMenu
      pinned={pinnedLinks}
      recent={links}
      {dupBases}
      onselect={(item) => { activate(item); }}
      ontogglepin={togglePin}
      {onfiles}
      onclose={() => { menuOpen = false; }}
    />
  {/if}
  <div class="recent-links-rail" class:above-vkb={aboveVkb}>
    <button
      type="button"
      class="rail-menu-btn"
      class:open={menuOpen}
      aria-label="Terminal menu"
      aria-haspopup="dialog"
      aria-expanded={menuOpen}
      title="Files, search and pinned links"
      onclick={() => { menuOpen = !menuOpen; }}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path d="M2.5 4.2h11M2.5 8h11M2.5 11.8h11" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
      </svg>
    </button>
    <div bind:this={railEl} class="recent-links-scroll">
      {#each mergedLinks as item (itemKey(item))}
        {@const label = formatChipLabel(item, dupBases)}
        <button
          type="button"
          class="recent-link-chip"
          class:is-url={item.kind === 'url'}
          class:is-current={item.currentTurn === true}
          class:is-pinned={item.pinned}
          class:is-fresh={freshKeys.has(itemKey(item))}
          animate:glide
          title={item.target}
          onpointerdown={(e) => {
            if (e.pointerType === 'mouse') e.preventDefault();
            gesture.start(e, item, label);
          }}
          oncontextmenu={(e) => {
            e.preventDefault();
            menuOpen = false;
            ctxMenu = { item, x: e.clientX, y: e.clientY };
          }}
          onclick={(e) => {
            if (gesture.consumeClick()) return;
            activate(item, e.currentTarget);
          }}
        >
          {#if item.pinned}
            <svg class="pin-ic" viewBox="0 0 16 16" aria-hidden="true">
              <path d="M5.5 2.5h5l-.8 3.6 1.8 1.9v1H8.6v4.5l-.6.7-.6-.7V9H4.5V8l1.8-1.9z" fill="currentColor" />
            </svg>
          {:else if item.kind === 'file'}
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M4 2.5h5l3 3v8H4zM9 2.5v3h3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" />
            </svg>
          {:else}
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M6.5 9.5 12 4m-3.5 0H12v3.5M10.5 9.5v2.5a1 1 0 0 1-1 1h-5.5a1 1 0 0 1-1-1V6.5a1 1 0 0 1 1-1H6.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          {/if}
          <span>{label}</span>
        </button>
      {/each}
    </div>
  </div>
</div>
{#if dragVisual}
  <div
    class="chip-drag-ghost"
    class:over-drop={dragVisual.overDrop}
    use:portalToBody
    style:left="{dragVisual.x}px"
    style:top="{dragVisual.y}px"
    aria-hidden="true"
  >
    <span>{dragVisual.label}</span>
    {#if dragVisual.overDrop}<span class="drop-badge">Insert</span>{/if}
  </div>
{/if}
{#if ctxMenu}
  <ChipContextMenu
    item={ctxMenu.item}
    x={ctxMenu.x}
    y={ctxMenu.y}
    oninsert={insertItem}
    ontogglepin={togglePin}
    onclose={() => { ctxMenu = null; }}
  />
{/if}

<style>
  .recent-links-wrap {
    position: relative;
    flex: none;
  }
  .recent-links-rail {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
  }
  .recent-links-rail.above-vkb {
    padding-bottom: 8px;
  }
  .rail-menu-btn {
    flex: none;
    width: 24px;
    height: 22px;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--veil);
    border-radius: var(--r-pill);
    background: var(--row);
    color: var(--fg-soft);
    cursor: pointer;
    user-select: none;
    -webkit-user-select: none;
  }
  .rail-menu-btn:active,
  .rail-menu-btn.open {
    background: oklch(from var(--ind-check) l c h / 0.2);
    border-color: oklch(from var(--ind-check) l c h / 0.5);
    color: var(--accent-fg);
  }
  .rail-menu-btn svg {
    width: 12px;
    height: 12px;
  }
  .recent-links-scroll {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
    -webkit-overflow-scrolling: touch;
    touch-action: pan-x;
  }
  .recent-links-scroll::-webkit-scrollbar {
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
    border: 1px solid var(--veil);
    border-radius: var(--r-pill);
    background: var(--row);
    color: var(--fg-soft);
    font:
      500 11.5px / 1 -apple-system,
      system-ui,
      sans-serif;
    white-space: nowrap;
    cursor: pointer;
    user-select: none;
    -webkit-user-select: none;
    transition:
      background var(--state) ease,
      border-color var(--state) ease,
      color var(--state) ease;
  }
  .recent-link-chip.is-url {
    max-width: 210px;
  }
  .recent-link-chip.is-pinned {
    border-color: oklch(from var(--ind-check) l c h / 0.36);
    background: var(--accent-wash);
    color: var(--accent-fg);
  }
  .recent-link-chip.is-current {
    background: oklch(from var(--ind-check) l c h / 0.14);
    border-color: oklch(from var(--ind-check) l c h / 0.42);
    color: var(--accent-fg);
  }
  .recent-link-chip.is-fresh {
    animation:
      chip-slide-in var(--move) var(--glide) both,
      chip-cool 2.4s ease-out both;
  }
  .recent-link-chip.is-current.is-fresh {
    animation:
      chip-slide-in var(--move) var(--glide) both,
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
      background: oklch(from var(--ind-check) l c h / 0.42);
      border-color: var(--ind-check);
      color: var(--accent-fg);
    }
    100% {
      background: var(--row);
      border-color: var(--veil);
      color: var(--fg-soft);
    }
  }
  @keyframes chip-cool-current {
    0%,
    18% {
      background: oklch(from var(--ind-check) l c h / 0.42);
      border-color: var(--ind-check);
      color: var(--accent-fg);
    }
    100% {
      background: oklch(from var(--ind-check) l c h / 0.14);
      border-color: oklch(from var(--ind-check) l c h / 0.42);
      color: var(--accent-fg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .recent-link-chip.is-fresh,
    .recent-link-chip.is-current.is-fresh {
      animation: none;
    }
  }
  .recent-link-chip:active {
    background: var(--surface-hi);
  }
  .recent-link-chip svg {
    flex: none;
    width: 12px;
    height: 12px;
    opacity: 0.78;
  }
  .recent-link-chip svg.pin-ic {
    width: 11px;
    height: 11px;
    opacity: 0.92;
    color: var(--ind-check-fg);
  }
  .recent-link-chip span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip-drag-ghost {
    position: fixed;
    z-index: 70;
    transform: translate(-50%, -130%);
    pointer-events: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 240px;
    padding: 5px 10px;
    border-radius: var(--r-pill);
    border: 1px solid var(--veil-strong);
    background: oklch(from var(--accent-wash) l c h / 0.94);
    color: var(--fg);
    font:
      500 12px / 1.1 -apple-system,
      system-ui,
      sans-serif;
    white-space: nowrap;
    box-shadow: 0 8px 22px var(--shadow);
  }
  .chip-drag-ghost > span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip-drag-ghost.over-drop {
    border-color: var(--ind-check);
    background: oklch(from var(--accent-bg) l c h / 0.96);
  }
  .drop-badge {
    flex: none;
    padding: 2px 6px;
    border-radius: var(--r-pill);
    background: var(--accent-solid);
    color: var(--on-solid);
    font-size: 10px;
    font-weight: 600;
  }
</style>
