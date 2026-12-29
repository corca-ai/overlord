<script lang="ts">
  import { tick, untrack } from 'svelte';
  import CopyButton from './CopyButton.svelte';
  import { drawerMemory } from './drawer-memory';
  import { api, errorMessage, record } from './protocol';
  import type { DrawerRoute } from './route';
  import { diffRuns, isOutside, parentDir, parseFileEntries, parseGitFiles, placeOf, readFirst, type FileEntry, type GitFile } from './file-drawer';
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

  const tab = $derived(route.tab);
  const memory = untrack(() => drawerMemory(url, pane));
  let gitLoading = $state(false);
  let gitError = $state('');
  let filesLoading = $state(false);
  let filesError = $state('');
  /** More files match than are listed, or not every folder was looked at. */
  let moreFiles = $state(false);

  let isRepo = $state(true);
  let branch = $state('');
  let gitFiles = $state<GitFile[]>([]);
  let gitLoaded = false;
  let diffFile = $state<GitFile | null>(null);
  let diffText = $state('');
  let diffTruncated = $state(false);
  let diffCommitted = $state(false);
  let diffLoading = $state(false);
  const openDiff = $derived(tab === 'changes' ? diffFile : null);
  const dir = $derived(tab === 'files' ? route.dir : '');
  /** How many there were when they were last asked for. */
  let changes = $state(memory.changes);

  let search = $state(memory.search);
  let entries = $state.raw<FileEntry[]>(memory.entries);
  let rootName = $state(memory.root);
  /** What `entries` lists. Until it is what was asked for, there is nothing to show. */
  let listed = $state(memory.listed);
  let asked = $state('');
  let lastDiff = $state(memory.diff);
  let listEl = $state<HTMLElement | null>(null);
  const listKey = $derived(tab === 'changes' ? 'changes' : asked);
  const listReady = $derived(tab === 'changes' ? !gitLoading : listed === asked);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let moreChanges = $state(false);
  let gitSeq = 0, diffSeq = 0, filesSeq = 0;

  function applyGitStatus(res: Record<string, unknown>): void {
    isRepo = res['is_repo'] === true;
    branch = String(res['branch'] ?? '');
    gitFiles = parseGitFiles(res['files']); moreChanges = res['more'] === true;
    gitLoaded = true;
    memory.changes = changes = gitFiles.length;
    const match = route.diff ? gitFiles.find((f) => f.path === route.diff) : undefined;
    if (match && diffFile?.path === route.diff) diffFile = match;
    const nothing = memory.resuming && gitFiles.length === 0 && !route.diff;
    memory.resuming = false;
    if ((!isRepo || nothing) && route.tab === 'changes') onroute({ tab: 'files', dir: memory.dir, diff: '' }, true);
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
      const q = `pane=${encodeURIComponent(pane)}&path=${encodeURIComponent(file.path)}&root=1${since ? `&since=${since}` : ''}`;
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
    asked = q.trim() ? `?${q.trim()}` : `/${dir}`;
    const key = asked;
    try {
      const params = `pane=${encodeURIComponent(pane)}&dir=${encodeURIComponent(dir)}&q=${encodeURIComponent(q)}`;
      const res = record(await api(url, `/api/files?${params}`));
      if (seq !== filesSeq) return;
      memory.resuming = false;
      memory.entries = entries = parseFileEntries(res['entries']);
      memory.listed = listed = key;
      moreFiles = res['truncated'] === true;
      memory.root = rootName = baseName(String(res['root'] ?? ''));
    } catch (e: unknown) {
      if (seq !== filesSeq) return;
      // The folder it was left at is gone, or the terminal has moved to another project.
      if (memory.resuming && dir) goTo('', true);
      else filesError = errorMessage(e);
    } finally {
      if (seq === filesSeq) filesLoading = false;
    }
  }

  function setSearch(value: string): void {
    clearTimeout(searchTimer);
    memory.search = search = value;
  }

  function goTo(dir: string, replace = false): void {
    memory.resuming = false;
    const searched = search !== '';
    setSearch('');
    if (dir !== route.dir) onroute({ tab: 'files', dir, diff: '' }, replace);
    else if (searched) void loadFiles(dir, '');
  }

  /** From a diff to a folder, whatever was searched for there before. */
  function browse(dir: string): void {
    setSearch('');
    onroute({ tab: 'files', dir, diff: '' });
  }

  function openFile(path: string, startPreview?: boolean): void {
    memory.file = path;
    onopenfile(path, startPreview);
  }

  function onSearchInput(value: string): void {
    setSearch(value);
    searchTimer = setTimeout(() => {
      void loadFiles(route.dir, search);
    }, 180);
  }

  function switchTab(next: 'changes' | 'files'): void {
    clearTimeout(searchTimer);
    memory.resuming = false;
    // From a folder outside, the tab is the way back to the project.
    if (next === 'files' && isOutside(route.dir)) goTo('');
    // From a diff to its list, or to the folder the file lies in.
    else if (diffFile) onroute({ tab: next, dir: next === 'files' ? parentDir(placeOf(cwd, diffFile.abs || diffFile.path).dir) : '', diff: '' });
    else if (next !== tab) onroute({ tab: next, dir: next === 'files' && !isOutside(memory.dir) ? memory.dir : '', diff: '' });
  }

  function refresh(): void {
    if (tab === 'changes') {
      if (diffFile) void loadDiff(diffFile, route.since);
      else void loadGitStatus();
    } else {
      void loadFiles(route.dir, search);
    }
  }

  let diffSinceLoaded: number | undefined;
  function leaveDiff(): void {
    // One still on its way must not open it again.
    diffSeq++;
    diffFile = null;
    diffSinceLoaded = undefined;
  }
  function syncChangesRoute(diff: string, since?: number): void {
    if (!gitLoaded) void loadGitStatus();
    if (!diff) {
      leaveDiff();
      return;
    }
    memory.diff = lastDiff = diff;
    if (diffFile?.path === diff && diffSinceLoaded === since) return;
    diffSinceLoaded = since;
    const found = gitFiles.find((f) => f.path === diff) ?? { path: diff, abs: '', status: 'M', previewable: false };
    void loadDiff(found, since);
  }

  $effect(() => {
    const { tab: nextTab, dir, diff, since } = route;
    untrack(() => {
      clearTimeout(searchTimer);
      // A diff can be opened from outside the browser, and is then not where it was left.
      if (!diff) memory.tab = nextTab;
      if (nextTab === 'changes') {
        syncChangesRoute(diff, since);
        return;
      }
      leaveDiff();
      if (dir !== memory.dir) setSearch('');
      memory.dir = dir;
      void loadFiles(dir, search);
    });
  });

  // A list comes back at the height it was left at.
  $effect(() => {
    const list = listEl, key = listKey;
    if (!list || !listReady) return;
    void tick().then(() => { list.scrollTop = memory.scrolls.get(key) ?? 0; });
  });
  function keepScroll(): void {
    if (listEl && listReady) memory.scrolls.set(listKey, listEl.scrollTop);
  }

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
      stopEsc();
    };
  });
</script>

<div class="file-preview drawer" class:vkb-shown={vkbOpen} role="dialog" aria-label={diffFile ? baseName(diffFile.path) : 'Project files and git changes'} tabindex="-1">
  {#if openDiff}
    <div class="file-body diff-body">
      {#if diffLoading}<p class="drawer-empty">Loading diff…</p>
      {:else if !diffText}<p class="drawer-empty">No textual diff available.</p>
      {:else}
        <pre class="diff-pre">{#each diffRuns(diffText) as run}<span class="run">{#each run as { line, kind }}<span class="dl {kind}">{line}{'\n'}</span>{/each}</span>{/each}</pre>
        {#if diffTruncated}<p class="drawer-empty">Diff truncated at 512 KB.</p>{/if}
      {/if}
    </div>
  {:else}
    {#if tab === 'changes'}
      <div class="file-body drawer-list" bind:this={listEl} onscroll={keepScroll}>
        <div class="drawer-items">
          {#if gitLoading}<p class="drawer-empty">Loading…</p>
          {:else if gitError}<p class="drawer-empty err">{gitError}</p>
          {:else if !isRepo}<p class="drawer-empty">Not a git repository.</p>
          {:else if gitFiles.length === 0}<p class="drawer-empty">Working tree clean.</p>
          {:else}
            {#each gitFiles as file (file.path)}
              <div class="drawer-row" class:last={file.path === lastDiff}>
                <button type="button" class="row-main" onclick={() => { onroute({ tab: 'changes', dir: '', diff: file.path }); }}>
                  <span class="git-st st-{file.status}">{file.status}</span>
                  <span class="row-path" title={file.path}>{file.path}</span>
                </button>
                {#if file.previewable}
                  <button type="button" class="row-act" onclick={() => { memory.diff = file.path; onopenfile(file.abs); }}>Edit</button>
                {/if}
              </div>
            {/each}
            {#if moreChanges}<p class="drawer-empty">There are more changes than these.</p>{/if}
          {/if}
        </div>
      </div>
    {:else}
      <div class="file-body drawer-list" bind:this={listEl} onscroll={keepScroll}>
        <div class="drawer-items">
          {#if filesLoading && listed !== asked}<p class="drawer-empty">Loading…</p>
          {:else if filesError}<p class="drawer-empty err">{filesError}</p>
          {:else if entries.length === 0}<p class="drawer-empty">{moreFiles ? 'Nothing found in the part that was searched.' : 'No files found.'}</p>
          {:else}
            {#each entries as entry (entry.path)}
              {#if entry.is_dir}
                <button type="button" class="drawer-row row-main" onclick={() => { goTo(entry.rel); }}>
                  <span class="dir-ic">▸</span>
                  <span class="row-path">{entry.name}/</span>
                </button>
              {:else}
                <button type="button" class="drawer-row row-main" class:last={entry.path === memory.file} class:muted={!entry.previewable} disabled={!entry.previewable} onclick={() => { openFile(entry.path, readFirst(entry.path)); }}>
                  <span class="file-ic">·</span>
                  <span class="row-path" title={entry.rel}>{search ? entry.rel : entry.name}</span>
                </button>
              {/if}
            {/each}
            {#if moreFiles}<p class="drawer-empty">There are more. Type more of the name.</p>{/if}
          {/if}
        </div>
      </div>
      {#if !isOutside(route.dir)}<div class="search-bar">
        <input
          type="search"
          placeholder="Search files…"
          value={search}
          oninput={(e) => { onSearchInput(e.currentTarget.value); }}
        />
      </div>{/if}
    {/if}
  {/if}
  <PanelBar {tab} ontab={switchTab} {changes} {full} {onfull} {onclose}>
    {#snippet path()}
      {#if openDiff}
        <FilePath path={openDiff.abs} title={openDiff.path} {cwd} {url} {pane} note={diffCommitted ? 'diff · committed' : 'diff'} onbrowse={browse} onopen={(path) => { openFile(path, readFirst(path)); }} onrefresh={refresh} />
      {:else}
        <FilePath folder={{ root: isOutside(dir) ? '/' : rootName || baseName(cwd) || 'Project', dir }} {cwd} {url} {pane} note={tab === 'changes' ? branch : ''} onbrowse={browse} onopen={(path) => { openFile(path, readFirst(path)); }} onrefresh={refresh} />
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
