<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import CopyButton from './CopyButton.svelte';
  import { Browsing } from './browsing.svelte.ts';
  import type { DrawerRoute } from './route';
  import { diffRuns, isOutside } from './file-drawer';
  import FilePath from './FilePath.svelte';
  import { hasOpenModal, onEscapeCapture } from './dom-guards';
  import PanelBar from './PanelBar.svelte';
  import { baseName, PREVIEW_DOC_EXT } from './files';

  interface Props {
    url: string;
    pane: string;
    cwd: string;
    route: DrawerRoute;
    vkbOpen?: boolean;
    onroute: (next: DrawerRoute, replace?: boolean) => void;
    onopenfile: (absPath: string, startPreview?: boolean) => void;
    full?: boolean;
    /** Given only where the panel shares the window, so it has room to grow into. */
    onfull?: ((full: boolean) => void) | undefined;
    onclose: () => void;
  }
  let { url, pane, cwd, route, vkbOpen = false, onroute, onopenfile, full = false, onfull, onclose }: Props = $props();

  const at: Browsing = untrack(() => new Browsing({ url, pane, cwd: () => cwd, route: () => route, go: (next, replace) => { onroute(next, replace); }, open: (path) => { onopenfile(path); } }));
  const { changes, diff, memory } = at;
  const { tab, dir, openDiff, entries, search } = $derived(at);
  let listEl = $state<HTMLElement | null>(null);
  $effect(() => { void [route.tab, route.dir, route.diff, route.since]; untrack(() => { at.follow(); }); });
  onDestroy(() => { at.destroy(); });
  const openFile = (path: string): void => { at.openFile(path); };
  const browse = (to: string): void => { at.browse(to); };
  const refresh = (): void => { at.refresh(); };

  // A list comes back at the height it was left at.
  $effect(() => {
    const list = listEl, { key, ready } = at;
    if (!list || !ready) return;
    void tick().then(() => { list.scrollTop = memory.scrolls.get(key) ?? 0; });
  });
  function keepScroll(): void {
    if (listEl && at.ready) memory.scrolls.set(at.key, listEl.scrollTop);
  }

  $effect(() => {
    const stopEsc = onEscapeCapture((e) => {
      if (hasOpenModal()) return;
      if (document.activeElement?.id === 'terminal-input') return;
      e.preventDefault();
      e.stopPropagation();
      if (full) onfull?.(false);
      else if (diff.file) onroute({ tab: 'changes', dir: '', diff: '' });
      else onclose();
    });
    return stopEsc;
  });
</script>

<div class="file-preview drawer" class:vkb-shown={vkbOpen} role="dialog" aria-label={diff.file ? baseName(diff.file.path) : 'Project files and git changes'} tabindex="-1">
  {#if openDiff}
    <div class="file-body diff-body">
      {#if diff.loading}<p class="drawer-empty">Loading diff…</p>
      {:else if !diff.text}<p class="drawer-empty">No textual diff available.</p>
      {:else}
        <pre class="diff-pre">{#each diffRuns(diff.text) as run}<span class="run">{#each run as { line, kind }}<span class="dl {kind}">{line}{'\n'}</span>{/each}</span>{/each}</pre>
        {#if diff.truncated}<p class="drawer-empty">Diff truncated at 512 KB.</p>{/if}
      {/if}
    </div>
  {:else}
    {#if tab === 'changes'}
      <div class="file-body drawer-list" bind:this={listEl} onscroll={keepScroll}>
        <div class="drawer-items">
          {#if changes.loading}<p class="drawer-empty">Loading…</p>
          {:else if changes.error}<p class="drawer-empty err">{changes.error}</p>
          {:else if !changes.isRepo}<p class="drawer-empty">Not a git repository.</p>
          {:else if changes.files.length === 0}<p class="drawer-empty">Working tree clean.</p>
          {:else}
            {#each changes.files as file (file.path)}
              <div class="drawer-row" class:last={file.path === at.lastDiff}>
                <button type="button" class="row-main" onclick={() => { onroute({ tab: 'changes', dir: '', diff: file.path }); }}>
                  <span class="git-st st-{file.status}">{file.status}</span>
                  <span class="row-path" title={file.path}>{file.path}</span>
                </button>
                {#if file.previewable}
                  <button type="button" class="row-act" onclick={() => { memory.diff = file.path; onopenfile(file.abs, false); }}>Edit</button>
                {/if}
              </div>
            {/each}
            {#if changes.more}<p class="drawer-empty">There are more changes than these.</p>{/if}
          {/if}
        </div>
      </div>
    {:else}
      <div class="file-body drawer-list" bind:this={listEl} onscroll={keepScroll}>
        <div class="drawer-items">
          {#if at.loading && !at.ready}<p class="drawer-empty">Loading…</p>
          {:else if at.error}<p class="drawer-empty err">{at.error}</p>
          {:else if entries.length === 0}<p class="drawer-empty">{at.more ? 'Nothing found in the part that was searched.' : 'No files found.'}</p>
          {:else}
            {#each entries as entry (entry.path)}
              {#if entry.is_dir}
                <button type="button" class="drawer-row row-main" onclick={() => { at.goTo(entry.rel); }}>
                  <span class="dir-ic">▸</span>
                  <span class="row-path">{entry.name}/</span>
                </button>
              {:else}
                <button type="button" class="drawer-row row-main" class:last={entry.path === memory.file} class:muted={!entry.previewable} disabled={!entry.previewable} onclick={() => { openFile(entry.path); }}>
                  <span class="file-ic">·</span>
                  <span class="row-path" title={entry.rel}>{search ? entry.rel : entry.name}</span>
                </button>
              {/if}
            {/each}
            {#if at.more}<p class="drawer-empty">There are more. Type more of the name.</p>{/if}
          {/if}
        </div>
      </div>
      {#if !isOutside(route.dir)}<div class="search-bar">
        <input
          type="search"
          placeholder="Search files…"
          value={search}
          oninput={(e) => { at.searchFor(e.currentTarget.value); }}
        />
      </div>{/if}
    {/if}
  {/if}
  <PanelBar {tab} ontab={(next) => { at.switchTab(next); }} changes={at.count} {full} {onfull} {onclose}>
    {#snippet path()}
      {#if openDiff}
        <FilePath path={openDiff.abs} title={openDiff.path} {cwd} {url} {pane} note={diff.committed ? 'diff · committed' : 'diff'} onbrowse={browse} onopen={openFile} onrefresh={refresh} />
      {:else}
        <FilePath folder={{ root: isOutside(dir) ? '/' : at.root || baseName(cwd) || 'Project', dir }} {cwd} {url} {pane} note={tab === 'changes' ? changes.branch : ''} onbrowse={browse} onopen={openFile} onrefresh={refresh} />
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if openDiff}
        {#if openDiff.previewable}
          <button type="button" class="icon-btn" aria-label="Edit" title="Edit" onclick={() => { onopenfile(openDiff.abs, false); }}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>
          </button>
          {#if PREVIEW_DOC_EXT.test(openDiff.path)}
            <button type="button" class="icon-btn" aria-label="Preview" title="Preview" onclick={() => { onopenfile(openDiff.abs, true); }}>
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>
            </button>
          {/if}
        {/if}
        <CopyButton label="Copy path" icon="path" text={() => openDiff.abs || openDiff.path} />
      {/if}
    {/snippet}
  </PanelBar>
</div>

<style>
  .drawer-list { flex-direction: column; padding: calc(var(--st) + 6px) 0 6px; }
  .drawer-items { margin-top: auto; display: flex; flex-direction: column; width: 100%; }
  .drawer-empty { margin: 0; padding: 20px 14px; color: var(--dim); font-size: calc(12px * var(--ui-scale, 1)); }
  .drawer-empty.err { color: var(--err-fg); }
  .drawer-row { flex: none; display: flex; align-items: center; min-height: calc(38px * var(--ui-scale, 1)); border-top: 1px solid oklch(from var(--surface) l c h / 0.6); }
  .row-main { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; padding: 6px 12px; text-align: left; color: var(--fg); background: none; font-family: var(--mono); font-size: calc(13px * var(--ui-scale, 1)); line-height: 1.3; }
  .drawer-row.row-main { flex: none; width: 100%; }
  .drawer-row.last { background: var(--accent-wash); }
  .row-main:active { background: var(--row); }
  .row-main.muted { color: var(--dim); opacity: 0.55; }
  .row-path { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row-act { flex: none; margin-right: 10px; padding: 4px 10px; border-radius: var(--r-control); background: var(--surface); box-shadow:var(--raised); color: var(--fg); font-family: var(--mono); font-size: calc(11px * var(--ui-scale, 1)); line-height: 1; }
  .git-st { flex: none; width: 18px; text-align: center; font-family: var(--mono); font-weight: 700; font-size: calc(11px * var(--ui-scale, 1)); line-height: 1; }
  .st-M { color: var(--need); }
  .st-A, .st-\? { color: var(--ind-work); }
  .st-D { color: var(--err); }
  .st-R, .st-U { color: var(--work); }
  .dir-ic { flex: none; width: 14px; color: var(--work); }
  .file-ic { flex: none; width: 14px; color: var(--dim); text-align: center; }
  .search-bar { flex: none; padding: 6px 8px; }
  .search-bar input { width: 100%; box-sizing: border-box; padding: 7px 10px; border-radius: var(--r-control); border: 1px solid var(--line-strong); background: var(--bg); color: var(--fg); font-family: var(--mono); font-size: max(16px, calc(16px * var(--ui-scale, 1))); line-height: 1.3; outline: none; }
  .search-bar input:focus { border-color: var(--work); }
  .diff-body { display: block; overflow-x: hidden; overflow-y: auto; }
  .diff-pre { margin: 0; padding: calc(var(--st) + 8px) 0 12px; font-family: var(--mono); font-size: var(--editor-font-size, 12px); line-height: var(--editor-line-height, 1.5); white-space: pre-wrap; overflow-wrap: anywhere; }
  .run { display: block; content-visibility: auto; contain-intrinsic-size: auto 1800px; }
  .dl { display: block; padding: 0 12px; }
  .dl.add { background: oklch(from var(--added-bg) l c h / 0.45); color: var(--added-fg); }
  .dl.del { background: oklch(from var(--removed-bg) l c h / 0.45); color: var(--removed-fg); }
  .dl.hunk { background: oklch(from var(--accent-wash) l c h / 0.5); color: var(--work); }
  .dl.meta { color: var(--dim); }
  /* Under a finger: targets of 44px, and a name shown whole instead of cut where two names still read alike. */
  @media (pointer: coarse) {
    .drawer-row { min-height: calc(44px * var(--ui-scale, 1)); }
    .drawer-row > .row-main { align-self: stretch; }
    .row-path { white-space: normal; overflow-wrap: anywhere; }
    .search-bar input { min-height: 44px; }
    .row-act { align-self: stretch; min-width: 44px; margin: 4px 8px 4px 0; padding: 0 12px; }
  }
</style>
