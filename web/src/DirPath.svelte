<script lang="ts">
  // The folder or the file being shown, as a path. Pressing a part of it lists what lies beside that part.
  import { onEscapeCapture } from './dom-guards';
  import { isOutside, parentDir, pathParts, type FileEntry } from './file-drawer';
  import { errorMessage } from './protocol';
  interface Props {
    root: string;
    dir: string;
    /** Without it the path cannot be moved by, only read. */
    load: ((dir: string) => Promise<FileEntry[]>) | undefined;
    ongo: (dir: string) => void;
    onopen: (path: string) => void;
  }
  let { root, dir, load, ongo, onopen }: Props = $props();
  /** What the neighbours are listed of, or null. */
  let menu = $state<string | null>(null);
  const parts = $derived(pathParts(dir)), top = $derived(isOutside(dir) ? '/' : '');
  let entries = $state.raw<FileEntry[] | null>(null);
  let failed = $state('');
  let left = $state(0);

  function toggle(e: MouseEvent, target: string): void {
    if (menu === target) { menu = null; return; }
    const part = e.currentTarget as HTMLElement, bar = part.closest('.dir-path');
    left = part.getBoundingClientRect().left - (bar?.getBoundingClientRect().left ?? 0);
    menu = target;
  }
  function pick(entry: FileEntry): void {
    menu = null;
    if (entry.is_dir) ongo(entry.rel);
    else onopen(entry.path);
  }

  $effect(() => { void dir; menu = null; });
  $effect(() => {
    if (menu === null || !load) return;
    let current = true;
    entries = null;
    failed = '';
    load(parentDir(menu)).then(
      (found) => { if (current) entries = found; },
      (e: unknown) => { if (current) failed = errorMessage(e); },
    );
    const outside = (e: Event): void => {
      if (!(e.target instanceof Element && e.target.closest('.dir-path'))) menu = null;
    };
    // A press inside a page that is shown in a frame is known only by the focus going there.
    const left = (): void => { menu = null; };
    document.addEventListener('pointerdown', outside, true);
    window.addEventListener('blur', left);
    const stopEsc = onEscapeCapture((e) => {
      if (document.activeElement?.id === 'terminal-input') return;
      e.preventDefault();
      e.stopPropagation();
      menu = null;
    });
    return () => {
      current = false;
      document.removeEventListener('pointerdown', outside, true);
      window.removeEventListener('blur', left);
      stopEsc();
    };
  });

  /** The end of the path is what tells one folder from another. */
  function showEnd(node: HTMLElement, _dir: string): { update: (dir: string) => void } {
    const end = (): void => { node.scrollLeft = node.scrollWidth; };
    end();
    return { update: end };
  }
  function showCurrent(node: HTMLElement): void {
    const item = node.querySelector<HTMLElement>('[aria-current]') ?? node.querySelector<HTMLElement>('button');
    item?.focus({ preventScroll: true });
    if (item) node.scrollTop = item.offsetTop - (node.clientHeight - item.offsetHeight) / 2;
  }
  function onkeydown(e: KeyboardEvent & { currentTarget: HTMLElement }): void {
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const items = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('button:enabled')];
    const at = items.findIndex((item) => item === document.activeElement);
    items[(at + step + items.length) % items.length]?.focus();
  }
</script>

<div class="dir-path">
  {#if menu !== null}
    <div class="dir-menu" style:--at={`${left}px`} role="group" aria-label="Beside {menu}">
      {#if failed}<p class="note">{failed}</p>
      {:else if !entries}<p class="note">Loading…</p>
      {:else}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="dir-menu-list" use:showCurrent {onkeydown}>
          {#each entries as entry (entry.path)}
            <button type="button" class="item" class:file={!entry.is_dir} aria-current={entry.rel === menu ? 'true' : undefined} disabled={!entry.is_dir && !entry.previewable} onclick={() => { pick(entry); }}>
              <span class="mark" aria-hidden="true">{entry.is_dir ? '▸' : '·'}</span><span class="name">{entry.name}{entry.is_dir ? '/' : ''}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  {#if load}<button type="button" class="up" aria-label="Parent folder" title="Parent folder" disabled={dir === top} onclick={() => { menu = null; ongo(parentDir(dir)); }}>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 19V5"/><polyline points="5 12 12 5 19 12"/></svg>
  </button>{/if}
  <nav class="parts" aria-label="Path" use:showEnd={dir} onscroll={() => { menu = null; }}>
    <button type="button" class="part" class:here={dir === top} title={load && !top ? 'Project folder' : undefined} disabled={!load} onclick={() => { menu = null; ongo(top); }}>{root}</button>
    {#each parts as part (part.dir)}
      <span class="sep" aria-hidden="true">›</span>
      <button type="button" class="part" class:here={part.dir === dir} class:open={part.dir === menu} aria-haspopup="true" aria-expanded={part.dir === menu} title={part.dir} disabled={!load} onclick={(e) => { toggle(e, part.dir); }}>{part.name}</button>
    {/each}
  </nav>
</div>

<style>
  .dir-path { position:relative; flex:1; min-width:0; display:flex; align-items:center; gap:4px; font-family:var(--mono); font-size:calc(12px * var(--ui-scale, 1)); line-height:1.3; }
  .up { flex:none; width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:var(--r-control); color:var(--fg-muted); }
  .up:disabled { opacity:0.35; }
  .parts { flex:1; min-width:0; display:flex; align-items:center; overflow-x:auto; scrollbar-width:none; }
  .part { flex:none; min-height:28px; padding:0 6px; border-radius:var(--r-control); color:var(--dim); white-space:nowrap; }
  .part:disabled { cursor:default; }
  .part.here { color:var(--fg); font-weight:600; }
  .part.open { background:var(--accent-bg); color:var(--fg); }
  .sep { flex:none; color:var(--dim); }
  .dir-menu { position:absolute; z-index:2; bottom:calc(100% + 4px); left:clamp(0px, var(--at), max(0px, 100% - 260px)); width:260px; max-width:100%; overflow:hidden; border:1px solid var(--line-strong); border-radius:var(--r-panel); background:var(--bg); box-shadow:0 10px 28px var(--shadow); }
  .dir-menu-list { position:relative; max-height:min(320px, 40vh); overflow-y:auto; overscroll-behavior:contain; padding:4px; }
  .note { margin:0; padding:12px; color:var(--dim); }
  .item { width:100%; min-height:30px; display:flex; align-items:center; gap:8px; padding:4px 8px; border-radius:var(--r-control); color:var(--fg); text-align:left; }
  .item[aria-current] { background:var(--accent-bg); font-weight:600; }
  .item:disabled { opacity:0.45; }
  .mark { flex:none; width:12px; color:var(--work); }
  .file .mark { color:var(--dim); }
  .name { min-width:0; overflow-wrap:anywhere; }
  @media (hover: hover) { .part:hover:enabled, .up:hover:enabled, .item:hover:enabled:not([aria-current]) { background:var(--row); } }
  @media (pointer: coarse) { .up { width:44px; height:44px; } .part { min-height:44px; padding:0 8px; } .item { min-height:44px; } }
</style>
