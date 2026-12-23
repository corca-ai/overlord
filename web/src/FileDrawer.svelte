<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { untrack } from 'svelte';
  import { api, errorMessage, record } from './protocol';
  import type { DrawerRoute } from './route';
  import { diffLineClass, parentDir, parseFileEntries, parseGitFiles, type FileEntry, type GitFile } from './file-drawer';
  import { hasOpenModal, isCoarsePointer, onEscapeCapture } from './dom-guards';
  import PanelExpand from './PanelExpand.svelte';
  import { baseName, PREVIEW_DOC_EXT } from './files';

  interface Props {
    url: string;
    pane: string;
    route: DrawerRoute;
    vkbOpen?: boolean;
    onroute: (next: DrawerRoute, replace?: boolean) => void;
    onopenfile: (absPath: string, startPreview?: boolean) => void;
    full?: boolean;
    /** Given only where the panel shares the window, so it has room to grow into. */
    onfull?: ((full: boolean) => void) | undefined;
    onclose: () => void;
  }
  let { url, pane, route, vkbOpen = false, onroute, onopenfile, full = false, onfull, onclose }: Props = $props();

  const tab = $derived(route.tab);
  let gitLoading = $state(false);
  let gitError = $state('');
  let filesLoading = $state(false);
  let filesError = $state('');

  let isRepo = $state(true);
  let branch = $state('');
  let gitFiles = $state<GitFile[]>([]);
  let gitLoaded = false;
  let diffFile = $state<GitFile | null>(null);
  let diffText = $state('');
  let diffTruncated = $state(false);
  let diffCommitted = $state(false);
  let diffLoading = $state(false);
  let diffHeaderHidden = $state(false);
  let copied = $state<'' | 'diff' | 'path'>('');
  let copyTimer: ReturnType<typeof setTimeout> | undefined;

  async function copy(kind: 'diff' | 'path', text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      copied = kind;
      clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copied = '';
      }, 1500);
    } catch {
      /* clipboard permission unavailable */
    }
  }

  let currentDir = $state('');
  let search = $state('');
  let entries = $state<FileEntry[]>([]);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let gitSeq = 0, diffSeq = 0, filesSeq = 0;

  function applyGitStatus(res: Record<string, unknown>): void {
    isRepo = res['is_repo'] === true;
    branch = String(res['branch'] ?? '');
    gitFiles = parseGitFiles(res['files']);
    gitLoaded = true;
    const match = route.diff ? gitFiles.find((f) => f.path === route.diff) : undefined;
    if (match && diffFile?.path === route.diff) diffFile = match;
    if (!isRepo && route.tab === 'changes') onroute({ tab: 'files', dir: '', diff: '' }, true);
  }

  async function loadGitStatus(): Promise<void> {
    const seq = ++gitSeq;
    gitLoading = true;
    gitError = '';
    try {
      const res = record(await api(url, `/api/git-status?pane=${encodeURIComponent(pane)}`));
      if (seq === gitSeq) applyGitStatus(res);
    } catch (e: unknown) {
      if (seq === gitSeq) gitError = errorMessage(e);
    } finally {
      if (seq === gitSeq) gitLoading = false;
    }
  }

  async function loadDiff(file: GitFile, since?: number): Promise<void> {
    const seq = ++diffSeq;
    diffFile = file;
    diffLoading = true;
    diffHeaderHidden = false;
    diffText = '';
    diffTruncated = false;
    diffCommitted = false;
    try {
      const q = `pane=${encodeURIComponent(pane)}&path=${encodeURIComponent(file.path)}${since ? `&since=${since}` : ''}`;
      const res = record(await api(url, `/api/git-diff?${q}`));
      if (seq !== diffSeq) return;
      diffText = String(res['diff'] ?? '');
      diffTruncated = res['truncated'] === true;
      diffCommitted = res['committed'] === true;
      const abs = typeof res['abs'] === 'string' ? res['abs'] : '';
      if (abs && (!diffFile?.abs || !diffFile.previewable)) {
        diffFile = { ...file, abs, previewable: res['previewable'] === true };
      }
    } catch (e: unknown) {
      if (seq === diffSeq) diffText = `Failed to load diff: ${errorMessage(e)}`;
    } finally {
      if (seq === diffSeq) diffLoading = false;
    }
  }

  async function loadFiles(dir: string, q: string): Promise<void> {
    const seq = ++filesSeq;
    filesLoading = true;
    filesError = '';
    try {
      const params = `pane=${encodeURIComponent(pane)}&dir=${encodeURIComponent(dir)}&q=${encodeURIComponent(q)}`;
      const res = record(await api(url, `/api/files?${params}`));
      if (seq !== filesSeq) return;
      currentDir = String(res['dir'] ?? '');
      entries = parseFileEntries(res['entries']);
    } catch (e: unknown) {
      if (seq === filesSeq) filesError = errorMessage(e);
    } finally {
      if (seq === filesSeq) filesLoading = false;
    }
  }

  /** On a phone a document is opened to be read: rendered, not in the editor with the keyboard up. */
  const readFirst = (path: string): boolean | undefined => (isCoarsePointer() && PREVIEW_DOC_EXT.test(path) ? true : undefined);

  function onSearchInput(value: string): void {
    search = value;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      void loadFiles(currentDir, search);
    }, 180);
  }

  function switchTab(next: 'changes' | 'files'): void {
    clearTimeout(searchTimer);
    onroute({ tab: next, dir: next === 'files' ? currentDir : '', diff: '' });
  }

  function refresh(): void {
    if (tab === 'changes') {
      if (diffFile) void loadDiff(diffFile, route.since);
      else void loadGitStatus();
    } else {
      void loadFiles(currentDir, search);
    }
  }

  let diffSinceLoaded: number | undefined;
  function syncChangesRoute(diff: string, since?: number): void {
    if (!gitLoaded) void loadGitStatus();
    if (!diff) {
      diffFile = null;
      diffSinceLoaded = undefined;
      return;
    }
    if (diffFile?.path === diff && diffSinceLoaded === since) return;
    diffSinceLoaded = since;
    const found = gitFiles.find((f) => f.path === diff) ?? { path: diff, abs: '', status: 'M', previewable: false };
    void loadDiff(found, since);
  }

  $effect(() => {
    const { tab: nextTab, dir, diff, since } = route;
    untrack(() => {
      clearTimeout(searchTimer);
      if (nextTab === 'changes') {
        syncChangesRoute(diff, since);
        return;
      }
      diffFile = null;
      if (dir !== currentDir) search = '';
      void loadFiles(dir, search);
    });
  });

  $effect(() => {
    const stopEsc = onEscapeCapture((e) => {
      if (hasOpenModal()) return;
      if (document.activeElement?.id === 'terminal-input') return;
      e.preventDefault();
      e.stopPropagation();
      if (full) onfull?.(false);
      else if (diffFile) onroute({ tab: 'changes', dir: '', diff: '' });
      else onclose();
    });
    return () => {
      gitSeq++;
      diffSeq++;
      filesSeq++;
      clearTimeout(searchTimer);
      clearTimeout(copyTimer);
      stopEsc();
    };
  });
</script>

<div class="file-preview drawer" class:vkb-shown={vkbOpen} role="dialog" aria-label={diffFile ? baseName(diffFile.path) : 'Project files and git changes'} tabindex="-1">
  {#if tab === 'changes' && diffFile}
    <header class:hidden={diffHeaderHidden}>
      <span class="file-name" title={diffFile.path}>{baseName(diffFile.path)}</span>
      <span class="file-size">{diffCommitted ? 'diff · committed' : 'diff'}</span>
    </header>
    <div class="file-body diff-body" onscroll={(e) => { diffHeaderHidden = e.currentTarget.scrollTop > 8; }}>
      {#if diffLoading}<p class="drawer-empty">Loading diff…</p>
      {:else if !diffText}<p class="drawer-empty">No textual diff available.</p>
      {:else}
        <pre class="diff-pre">{#each diffText.split('\n') as line}<span class="dl {diffLineClass(line)}">{line}{'\n'}</span>{/each}</pre>
        {#if diffTruncated}<p class="drawer-empty">Diff truncated at 512 KB.</p>{/if}
      {/if}
    </div>
    <footer>
      <div class="file-actions">
        <button type="button" class="icon-btn" aria-label="Changes list" title="Changes list (Esc)" onclick={() => { onroute({ tab: 'changes', dir: '', diff: '' }); }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="19" y1="12" x2="5" y2="12"/><polyline points="12 19 5 12 12 5"/></svg>
        </button>
        {#if diffFile.previewable}
          <button type="button" class="icon-btn" aria-label="Edit" title="Edit" onclick={() => { if (diffFile) onopenfile(diffFile.abs, false); }}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>
          </button>
          {#if PREVIEW_DOC_EXT.test(diffFile.path)}
            <button type="button" class="icon-btn" aria-label="Preview" title="Preview" onclick={() => { if (diffFile) onopenfile(diffFile.abs, true); }}>
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>
            </button>
          {/if}
        {/if}
        {#if diffText}
          <button type="button" class="icon-btn" aria-label="Copy diff" title={copied === 'diff' ? 'Copied' : 'Copy diff'} onclick={() => { void copy('diff', diffText); }}>
            {#if copied === 'diff'}
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>
            {:else}
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
            {/if}
          </button>
        {/if}
        <button type="button" class="icon-btn" aria-label="Copy path" title={copied === 'path' ? 'Copied path' : 'Copy path'} onclick={() => { if (diffFile) void copy('path', diffFile.abs || diffFile.path); }}>
          {#if copied === 'path'}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
          {/if}
        </button>
        <button type="button" class="icon-btn" aria-label="Refresh" title="Refresh diff" onclick={refresh}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>
        </button>
      </div>
      {#if onfull}<PanelExpand {full} {onfull} />{/if}
      <button type="button" class="icon-btn file-close" aria-label="Close" title="Close" onclick={onclose}><CloseIcon /></button>
    </footer>
  {:else}
    {#if tab === 'changes'}
      <div class="file-body drawer-list">
        <div class="drawer-items">
          {#if gitLoading}<p class="drawer-empty">Loading…</p>
          {:else if gitError}<p class="drawer-empty err">{gitError}</p>
          {:else if !isRepo}<p class="drawer-empty">Not a git repository.</p>
          {:else if gitFiles.length === 0}<p class="drawer-empty">Working tree clean.</p>
          {:else}
            {#each gitFiles as file (file.path)}
              <div class="drawer-row">
                <button type="button" class="row-main" onclick={() => { onroute({ tab: 'changes', dir: '', diff: file.path }); }}>
                  <span class="git-st st-{file.status}">{file.status}</span>
                  <span class="row-path" title={file.path}>{file.path}</span>
                </button>
                {#if file.previewable}
                  <button type="button" class="row-act" onclick={() => { onopenfile(file.abs); }}>Edit</button>
                {/if}
              </div>
            {/each}
          {/if}
        </div>
      </div>
    {:else}
      <div class="file-body drawer-list">
        <div class="drawer-items">
          {#if !search && currentDir}
            <button type="button" class="drawer-row row-main dir-up" onclick={() => { onroute({ tab: 'files', dir: parentDir(currentDir), diff: '' }); }}>
              <span class="dir-ic">↩</span>
              <span class="row-path">.. ({currentDir})</span>
            </button>
          {/if}
          {#if filesLoading}<p class="drawer-empty">Loading…</p>
          {:else if filesError}<p class="drawer-empty err">{filesError}</p>
          {:else if entries.length === 0}<p class="drawer-empty">No files found.</p>
          {:else}
            {#each entries as entry (entry.path)}
              {#if entry.is_dir}
                <button type="button" class="drawer-row row-main" onclick={() => { clearTimeout(searchTimer); search = ''; onroute({ tab: 'files', dir: entry.rel, diff: '' }); }}>
                  <span class="dir-ic">▸</span>
                  <span class="row-path">{entry.name}/</span>
                </button>
              {:else}
                <button type="button" class="drawer-row row-main" class:muted={!entry.previewable} disabled={!entry.previewable} onclick={() => { onopenfile(entry.path, readFirst(entry.path)); }}>
                  <span class="file-ic">·</span>
                  <span class="row-path" title={entry.rel}>{search ? entry.rel : entry.name}</span>
                </button>
              {/if}
            {/each}
          {/if}
        </div>
      </div>
      <div class="search-bar">
        <input
          type="search"
          placeholder="Search files…"
          value={search}
          oninput={(e) => { onSearchInput(e.currentTarget.value); }}
        />
      </div>
    {/if}

    <footer class="drawer-footer">
      <div class="drawer-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === 'changes'} class:active={tab === 'changes'} onclick={() => { switchTab('changes'); }}>
          Changes{#if gitFiles.length > 0}<span class="badge">{gitFiles.length}</span>{/if}
        </button>
        <button type="button" role="tab" aria-selected={tab === 'files'} class:active={tab === 'files'} onclick={() => { switchTab('files'); }}>
          Files
        </button>
      </div>
      {#if branch && tab === 'changes'}<span class="drawer-branch" title={branch}>{branch}</span>{/if}
      <button type="button" class="icon-btn drawer-icon" aria-label="Refresh" onclick={refresh}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>
      </button>
      {#if onfull}<PanelExpand {full} {onfull} />{/if}
      <button type="button" class="icon-btn file-close drawer-icon" aria-label="Close" onclick={onclose}><CloseIcon /></button>
    </footer>
  {/if}
</div>

<style>
  .drawer-footer { align-items: center; gap: 8px; }
  .drawer-tabs { display: flex; gap: 4px; }
  .drawer-tabs button { min-height: 28px; padding: 0 10px; border-radius: var(--r-control); background: var(--surface); box-shadow:var(--raised); color: var(--dim); font-family: var(--mono); font-weight: 600; font-size: calc(12px * var(--ui-scale, 1)); line-height: 1; display: inline-flex; align-items: center; gap: 5px; }
  .drawer-tabs button.active { background: var(--accent-bg); color: var(--fg); }
  .badge { padding: 1px 5px; border-radius: var(--r-panel); background: var(--accent-solid); color: var(--on-solid); font-size: calc(10px * var(--ui-scale, 1)); }
  .drawer-branch { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--dim); font-size: calc(11px * var(--ui-scale, 1)); }
  .drawer-icon { margin-left: auto; }
  .drawer-branch + .drawer-icon,
  .drawer-icon ~ .drawer-icon { margin-left: 0; }
  .drawer-list { flex-direction: column; padding: calc(var(--st) + 6px) 0 6px; }
  .drawer-items { margin-top: auto; display: flex; flex-direction: column; width: 100%; }
  .drawer-empty { margin: 0; padding: 20px 14px; color: var(--dim); font-size: calc(12px * var(--ui-scale, 1)); }
  .drawer-empty.err { color: var(--err-fg); }
  .drawer-row { flex: none; display: flex; align-items: center; min-height: calc(38px * var(--ui-scale, 1)); border-top: 1px solid oklch(from var(--surface) l c h / 0.6); }
  .row-main { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; padding: 6px 12px; text-align: left; color: var(--fg); background: none; font-family: var(--mono); font-size: calc(13px * var(--ui-scale, 1)); line-height: 1.3; }
  .drawer-row.row-main { flex: none; width: 100%; }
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
  /* The way up stays in reach however long the listing below it is. */
  .dir-up { position: sticky; top: 0; z-index: 1; color: var(--dim); background: var(--ground); border-bottom: 1px solid var(--line); }
  .search-bar { flex: none; padding: 8px 10px; border-top: 1px solid var(--line); }
  .search-bar input { width: 100%; box-sizing: border-box; padding: 7px 10px; border-radius: var(--r-control); border: 1px solid var(--line-strong); background: var(--bg); color: var(--fg); font-family: var(--mono); font-size: max(16px, calc(16px * var(--ui-scale, 1))); line-height: 1.3; outline: none; }
  .search-bar input:focus { border-color: var(--work); }
  .diff-body { display: block; overflow-x: hidden; overflow-y: auto; }
  .diff-pre { margin: 0; padding: calc(var(--st) + 36px) 0 12px; font-family: var(--mono); font-size: var(--editor-font-size, 12px); line-height: var(--editor-line-height, 1.5); white-space: pre-wrap; overflow-wrap: anywhere; }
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
    .drawer-tabs button { min-height: 44px; padding: 0 14px; }
    .search-bar input { min-height: 44px; }
    .row-act { align-self: stretch; min-width: 44px; margin: 4px 8px 4px 0; padding: 0 12px; }
  }
</style>
