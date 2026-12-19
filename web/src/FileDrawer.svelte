<script lang="ts">
  import { untrack } from 'svelte';
  import { api, errorMessage, record } from './protocol';
  import type { DrawerRoute } from './route';
  import { diffLineClass, parentDir, parseFileEntries, parseGitFiles, type FileEntry, type GitFile } from './file-drawer';
  import { hasOpenModal, isCoarsePointer, onEscapeCapture } from './dom-guards';
  import { PREVIEW_DOC_EXT } from './files';

  interface Props {
    url: string;
    pane: string;
    route: DrawerRoute;
    onroute: (next: DrawerRoute, replace?: boolean) => void;
    onopenfile: (absPath: string, startPreview?: boolean) => void;
    onclose: () => void;
  }
  let { url, pane, route, onroute, onopenfile, onclose }: Props = $props();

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
      if (diffFile) onroute({ tab: 'changes', dir: '', diff: '' });
      else onclose();
    });
    return () => {
      gitSeq++;
      diffSeq++;
      filesSeq++;
      clearTimeout(searchTimer);
      stopEsc();
    };
  });
</script>

<div class="file-preview drawer" role="dialog" aria-label="Project files and git changes" tabindex="-1">
  {#if tab === 'changes'}
    {#if diffFile}
      <div class="file-body diff-body">
        {#if diffLoading}<p class="drawer-empty">Loading diff…</p>
        {:else if !diffText}<p class="drawer-empty">No textual diff available.</p>
        {:else}
          <pre class="diff-pre">{#each diffText.split('\n') as line}<span class="dl {diffLineClass(line)}">{line}{'\n'}</span>{/each}</pre>
          {#if diffTruncated}<p class="drawer-empty">Diff truncated at 512 KB.</p>{/if}
        {/if}
      </div>
      <div class="diff-bar">
        <button type="button" onclick={() => { onroute({ tab: 'changes', dir: '', diff: '' }); }}>← Back</button>
        <span class="diff-path" title={diffFile.path}>{diffFile.path}</span>
        {#if diffCommitted}<span class="diff-badge">committed</span>{/if}
        {#if diffFile.previewable}
          {#if PREVIEW_DOC_EXT.test(diffFile.path)}
            <button type="button" class="edit-btn" onclick={() => { if (diffFile) onopenfile(diffFile.abs, true); }}>Preview</button>
          {/if}
          <button type="button" class="edit-btn" onclick={() => { if (diffFile) onopenfile(diffFile.abs, false); }}>Edit</button>
        {/if}
      </div>
    {:else}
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
    {/if}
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
    <button type="button" class="drawer-icon" aria-label="Refresh" onclick={refresh}>↻</button>
    <button type="button" class="drawer-icon" aria-label="Close" onclick={onclose}>✕</button>
  </footer>
</div>

<style>
  .drawer-footer { align-items: center; gap: 8px; }
  .drawer-tabs { display: flex; gap: 4px; }
  .drawer-tabs button { min-height: 28px; padding: 0 10px; border-radius: 6px; background: var(--surface); color: var(--dim); font-family: var(--mono); font-weight: 600; font-size: calc(12px * var(--ui-scale, 1)); line-height: 1; display: inline-flex; align-items: center; gap: 5px; }
  .drawer-tabs button.active { background: oklch(0.32 0.04 250); color: var(--fg); }
  .badge { padding: 1px 5px; border-radius: 9px; background: oklch(0.56 0.16 250); color: oklch(0.98 0.005 250); font-size: calc(10px * var(--ui-scale, 1)); }
  .drawer-branch { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--dim); font-size: calc(11px * var(--ui-scale, 1)); }
  .drawer-icon { margin-left: auto; min-width: 28px; min-height: 28px; border-radius: 6px; background: var(--surface); color: var(--fg); font-size: calc(13px * var(--ui-scale, 1)); display: inline-flex; align-items: center; justify-content: center; }
  .drawer-branch + .drawer-icon,
  .drawer-icon + .drawer-icon { margin-left: 0; }
  .drawer-list { flex-direction: column; padding: calc(var(--st) + 6px) 0 6px; }
  .drawer-items { margin-top: auto; display: flex; flex-direction: column; width: 100%; }
  .drawer-empty { margin: 0; padding: 20px 14px; color: var(--dim); font-size: calc(12px * var(--ui-scale, 1)); }
  .drawer-empty.err { color: var(--err-fg); }
  .drawer-row { flex: none; display: flex; align-items: center; min-height: calc(38px * var(--ui-scale, 1)); border-top: 1px solid oklch(0.24 0.012 250 / 0.6); }
  .row-main { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; padding: 6px 12px; text-align: left; color: var(--fg); background: none; font-family: var(--mono); font-size: calc(13px * var(--ui-scale, 1)); line-height: 1.3; }
  .drawer-row.row-main { flex: none; width: 100%; }
  .row-main:active { background: var(--row); }
  .row-main.muted { color: var(--dim); opacity: 0.55; }
  .row-path { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row-act { flex: none; margin-right: 10px; padding: 4px 10px; border-radius: 5px; background: var(--surface); color: var(--fg); font-family: var(--mono); font-size: calc(11px * var(--ui-scale, 1)); line-height: 1; }
  .git-st { flex: none; width: 18px; text-align: center; font-family: var(--mono); font-weight: 700; font-size: calc(11px * var(--ui-scale, 1)); line-height: 1; }
  .st-M { color: var(--need); }
  .st-A, .st-\? { color: var(--ind-work); }
  .st-D { color: var(--err); }
  .st-R, .st-U { color: var(--work); }
  .dir-ic { flex: none; width: 14px; color: var(--work); }
  .file-ic { flex: none; width: 14px; color: var(--dim); text-align: center; }
  /* The way up stays in reach however long the listing below it is. */
  .dir-up { position: sticky; top: 0; z-index: 1; color: var(--dim); background: var(--termbg); border-bottom: 1px solid var(--line); }
  .search-bar { flex: none; padding: 8px 10px; border-top: 1px solid var(--line); }
  .search-bar input { width: 100%; box-sizing: border-box; padding: 7px 10px; border-radius: 6px; border: 1px solid var(--line-strong); background: var(--bg); color: var(--fg); font-family: var(--mono); font-size: max(16px, calc(16px * var(--ui-scale, 1))); line-height: 1.3; outline: none; }
  .search-bar input:focus { border-color: var(--work); }
  .diff-bar { flex: none; display: flex; align-items: center; gap: 8px; padding: 6px 10px; border-top: 1px solid var(--line); background: var(--bg); }
  .diff-bar button { min-height: 30px; padding: 0 10px; border-radius: 5px; background: var(--surface); color: var(--fg); font-family: var(--mono); font-size: calc(12px * var(--ui-scale, 1)); line-height: 1; }
  .diff-bar .edit-btn { background: oklch(0.56 0.16 250); color: oklch(0.98 0.005 250); font-weight: 600; }
  .diff-path { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--fg-muted); font-size: calc(12px * var(--ui-scale, 1)); }
  .diff-badge { flex: none; padding: 1px 6px; border-radius: 999px; font-size: 10px; font-weight: 500; color: oklch(0.84 0.08 256); background: oklch(0.66 0.24 256 / 0.16); border: 1px solid oklch(0.66 0.24 256 / 0.35); }
  .diff-body { display: block; overflow-x: hidden; overflow-y: auto; }
  .diff-pre { margin: 0; padding: 8px 0; font-family: var(--mono); font-size: var(--editor-font-size, 12px); line-height: var(--editor-line-height, 1.5); white-space: pre-wrap; overflow-wrap: anywhere; }
  .dl { display: block; padding: 0 10px; }
  .dl.add { background: oklch(0.28 0.06 150 / 0.45); color: oklch(0.84 0.12 150); }
  .dl.del { background: oklch(0.28 0.06 25 / 0.45); color: oklch(0.82 0.12 25); }
  .dl.hunk { background: oklch(0.26 0.04 250 / 0.5); color: var(--work); }
  .dl.meta { color: var(--dim); }
  /* Under a finger: targets of 44px, and a name shown whole instead of cut where two names still read alike. */
  @media (pointer: coarse) {
    .drawer-row { min-height: calc(44px * var(--ui-scale, 1)); }
    .drawer-row > .row-main { align-self: stretch; }
    .row-path { white-space: normal; overflow-wrap: anywhere; }
    .drawer-tabs button, .drawer-icon, .diff-bar button { min-height: 44px; }
    .drawer-tabs button { padding: 0 14px; }
    .drawer-icon { min-width: 44px; }
    .search-bar input { min-height: 44px; }
    .row-act { align-self: stretch; min-width: 44px; margin: 4px 8px 4px 0; padding: 0 12px; }
  }
</style>
