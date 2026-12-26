<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { onMount, tick } from 'svelte';
  import type { RecentLink } from './protocol';
  import { isCoarsePointer, onEscapeCapture, returnFocus } from './dom-guards';
  import { baseName, formatChipLabel, formatSubPath, itemKey, partitionLinks, type RailLink } from './recent-links';

  interface Props {
    pinned: readonly RecentLink[];
    recent: readonly RecentLink[];
    dupBases: ReadonlyMap<string, number>;
    onfiles: () => void;
    onselect: (item: RecentLink) => void;
    ontogglepin: (item: RecentLink) => void;
    onclose: () => void;
  }

  let { pinned, recent, dupBases, onfiles, onselect, ontogglepin, onclose }: Props = $props();

  let query = $state('');
  let activeIndex = $state(0);
  let searchInput = $state<HTMLInputElement | null>(null);
  let list = $state<HTMLElement | null>(null);

  const groups = $derived(partitionLinks(pinned, recent, query));
  const flatItems = $derived<RailLink[]>([...groups.pinned, ...groups.recent]);

  $effect(() => {
    void query;
    activeIndex = 0;
  });

  $effect(() => {
    if (activeIndex >= flatItems.length) {
      activeIndex = Math.max(0, flatItems.length - 1);
    }
  });

  onMount(() => {
    giveBack = returnFocus();
    if (!isCoarsePointer()) searchInput?.focus();
    const outside = (e: Event): void => {
      // The keyboard types into the search box: pressing it is not leaving the menu.
      if (!(e.target instanceof Element && e.target.closest('.recent-links-wrap, .vkb-dock'))) onclose();
    };
    const stopEsc = onEscapeCapture((e) => {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      giveBack();
    });
    document.addEventListener('pointerdown', outside, true);
    return () => {
      document.removeEventListener('pointerdown', outside, true);
      stopEsc();
    };
  });

  /** The pointer picks only what is in sight already; the arrow keys go beyond. */
  function goTo(index: number): void {
    activeIndex = index;
    void tick().then(() => list?.querySelector('.chip-menu-row.active')?.scrollIntoView({ block: 'nearest' }));
  }

  let giveBack = (): void => {};
  let pointed = '';
  /** Rows that scroll past under a resting pointer are not pointed at. */
  function pointAt(e: PointerEvent, index: number): void {
    const at = `${e.clientX} ${e.clientY}`;
    if (at !== pointed && pointed) activeIndex = index;
    pointed = at;
  }

  function onSearchKeydown(e: KeyboardEvent): void {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (flatItems.length > 0) goTo((activeIndex + 1) % flatItems.length);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (flatItems.length > 0) goTo((activeIndex - 1 + flatItems.length) % flatItems.length);
    } else if (e.key === 'Enter') {
      const target = flatItems[activeIndex];
      if (!target) return;
      e.preventDefault();
      pick(target);
    }
  }

  function primaryLabel(item: RecentLink): string {
    return item.kind === 'file' ? baseName(item.target) : formatChipLabel(item, dupBases);
  }

  function pick(item: RecentLink): void {
    onselect(item);
    onclose();
    // A file takes the keyboard itself; a page opens beside this one.
    if (item.kind === 'url') giveBack();
  }
</script>

{#snippet linkRow(item: RailLink, idx: number)}
  <div class="chip-menu-row" class:active={idx === activeIndex} role="presentation" onpointermove={(e) => { pointAt(e, idx); }}>
    <button
      type="button"
      class="chip-menu-main"
      title={item.target}
      onclick={() => { pick(item); }}
    >
      {#if item.kind === 'file'}
        <svg class="row-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M4 2.5h5l3 3v8H4zM9 2.5v3h3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" />
        </svg>
      {:else}
        <svg class="row-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M6.5 9.5 12 4m-3.5 0H12v3.5M10.5 9.5v2.5a1 1 0 0 1-1 1h-5.5a1 1 0 0 1-1-1V6.5a1 1 0 0 1 1-1H6.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      {/if}
      <span class="row-text">
        <span class="row-title" class:is-current={item.currentTurn === true}>{primaryLabel(item)}</span>
        <span class="row-sub">{formatSubPath(item)}</span>
      </span>
    </button>
    <button
      type="button"
      class="chip-pin-btn"
      class:pinned={item.pinned}
      aria-label={item.pinned ? 'Unpin' : 'Pin'}
      aria-pressed={item.pinned}
      title={item.pinned ? 'Unpin' : 'Pin'}
      onclick={() => { ontogglepin(item); }}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path
          d="M5.5 2.5h5l-.8 3.6 1.8 1.9v1H8.6v4.5l-.6.7-.6-.7V9H4.5V8l1.8-1.9z"
          fill={item.pinned ? 'currentColor' : 'none'}
          stroke="currentColor"
          stroke-width="1.2"
          stroke-linejoin="round"
        />
      </svg>
    </button>
  </div>
{/snippet}

<div class="chip-menu" role="dialog" aria-label="Terminal menu" tabindex="-1">
  <div class="chip-menu-search">
    <svg class="search-icon" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.4" />
      <path d="m10.4 10.4 3.1 3.1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
    </svg>
    <input
      bind:this={searchInput}
      type="search"
      placeholder="Search files & links…"
      aria-label="Search files and links"
      value={query}
      oninput={(e) => { query = e.currentTarget.value; }}
      onkeydown={onSearchKeydown}
    />
    {#if query}
      <button type="button" class="search-clear" aria-label="Clear search" onclick={() => { query = ''; searchInput?.focus(); }}><CloseIcon size={12} /></button>
    {/if}
    <span class="search-count" aria-live="polite">{flatItems.length}</span>
  </div>
  <div class="chip-menu-list" bind:this={list}>
    {#if flatItems.length === 0}
      <p class="chip-menu-empty">{query ? 'No matching chips' : 'No chips yet'}</p>
    {:else}
      {#if groups.pinned.length > 0}
        <div class="chip-menu-section">Pinned ({groups.pinned.length})</div>
        {#each groups.pinned as item, i (itemKey(item))}
          {@render linkRow(item, i)}
        {/each}
      {/if}
      {#if groups.recent.length > 0}
        {#if groups.pinned.length > 0}
          <div class="chip-menu-section">Recent ({groups.recent.length})</div>
        {/if}
        {#each groups.recent as item, i (itemKey(item))}
          {@render linkRow(item, groups.pinned.length + i)}
        {/each}
      {/if}
    {/if}
  </div>
  <div class="chip-menu-foot">
    <button type="button" class="chip-menu-main" onclick={() => { onclose(); onfiles(); }}>
      <svg class="row-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
      <span class="row-title">Browse files</span>
    </button>
  </div>
</div>

<style>
  .chip-menu {
    position: absolute;
    left: 8px;
    right: 8px;
    bottom: calc(100% + 4px);
    max-width: 380px;
    max-height: min(360px, 58vh);
    z-index: 25;
    display: flex;
    flex-direction: column;
    border-radius: var(--r-panel);
    border: 1px solid var(--veil);
    background: oklch(from var(--bg) l c h / 0.97);
    box-shadow: 0 10px 28px var(--shadow);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
    overflow: hidden;
  }
  .chip-menu-search {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--veil-soft);
  }
  .search-icon {
    flex: none;
    width: 14px;
    height: 14px;
    color: var(--dim);
  }
  .chip-menu-search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--fg);
    font-family: -apple-system, system-ui, sans-serif;
    font-size: 13px;
    line-height: 1.3;
    outline: none;
  }
  .chip-menu-search input::placeholder {
    color: var(--dim);
  }
  .search-clear {
    flex: none;
    width: 22px;
    height: 22px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--r-control);
    background: var(--veil-soft);
    color: var(--dim);
    font-size: 11px;
  }
  .search-count {
    flex: none;
    padding: 2px 6px;
    border-radius: var(--r-pill);
    background: var(--veil-soft);
    color: var(--dim);
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1.1;
  }
  .chip-menu-foot {
    flex: none;
    display: flex;
    padding: 4px;
    border-top: 1px solid var(--veil-soft);
  }
  .chip-menu-foot button:hover {
    background: oklch(from var(--ind-check) l c h / 0.14);
  }
  .chip-menu-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 4px 0;
  }
  .chip-menu-section {
    padding: 6px 12px 3px;
    color: var(--dim);
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .chip-menu-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 4px;
  }
  .chip-menu-row.active {
    background: oklch(from var(--ind-check) l c h / 0.14);
  }
  .chip-menu-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r-control);
    background: transparent;
    color: var(--fg);
    text-align: left;
  }
  .row-icon {
    flex: none;
    width: 14px;
    height: 14px;
    color: var(--dim);
  }
  .row-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .row-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: -apple-system, system-ui, sans-serif;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--fg);
  }
  .row-title.is-current {
    color: var(--accent-ink);
  }
  .row-sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--dim);
  }
  .chip-pin-btn {
    flex: none;
    width: 28px;
    height: 28px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--r-control);
    background: transparent;
    color: var(--dim);
  }
  .chip-pin-btn:hover {
    background: var(--veil-soft);
    color: var(--fg);
  }
  .chip-pin-btn.pinned {
    color: var(--ind-check-fg);
  }
  .chip-pin-btn svg {
    width: 14px;
    height: 14px;
  }
  .chip-menu-empty {
    margin: 0;
    padding: 18px 12px;
    text-align: center;
    color: var(--dim);
    font-size: 12px;
  }
  @media (pointer: coarse) {
    .chip-menu-search input {
      font-size: 16px;
      min-height: 28px;
    }
    .chip-menu-main {
      min-height: 44px;
    }
    .chip-pin-btn {
      width: 40px;
      height: 40px;
    }
    .search-clear {
      width: 30px;
      height: 30px;
    }
  }
</style>
