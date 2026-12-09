<script lang="ts">
  import type { RecentLink } from './protocol';

  interface Props {
    links: readonly RecentLink[];
    aboveVkb?: boolean;
    onopenfile: (path: string) => void;
  }

  let { links, aboveVkb = false, onopenfile }: Props = $props();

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
    {#each links as item (item.kind + ':' + item.target)}
      <button
        type="button"
        class="recent-link-chip"
        class:is-url={item.kind === 'url'}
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
  }
  .recent-link-chip.is-url {
    max-width: 210px;
    color: oklch(0.79 0.08 235);
    border-color: oklch(0.68 0.1 235 / 0.28);
    background: oklch(0.22 0.02 240);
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
