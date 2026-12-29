<script lang="ts">
  // The part of the panel's toolbar that says where this is: the path of the file or the folder, which
  // leads through the project, its state, and the way to read it again.
  import DirPath from './DirPath.svelte';
  import RefreshButton from './RefreshButton.svelte';
  import { listFolder, placeOf } from './file-drawer';
  interface Props {
    /** The full path, or '' when this is not a file. */
    path?: string;
    title?: string;
    cwd: string;
    /** The folder that is listed, when no file is open. */
    folder?: { root: string; dir: string } | undefined;
    url: string;
    pane: string;
    note?: string;
    dirty?: boolean;
    /** Shows a folder. Without it the path is only read. */
    onbrowse?: ((dir: string) => void) | undefined;
    onopen: (path: string) => void;
    onrefresh?: (() => void) | undefined;
    refreshing?: boolean;
  }
  let { path = '', title = '', cwd, folder, url, pane, note = '', dirty = false, onbrowse, onopen, onrefresh, refreshing = false }: Props = $props();
  const place = $derived(folder ?? (path ? placeOf(cwd, path) : null));
  const pick = (picked: string): void => { if (picked !== path) onopen(picked); };
</script>

<div class="file-path">
  {#if place}
    <DirPath root={place.root} dir={place.dir} load={onbrowse && pane ? (dir) => listFolder(url, pane, dir) : undefined} ongo={(dir) => onbrowse?.(dir)} onopen={pick} />
  {:else}<span class="file-name">{path || title}</span>{/if}
  {#if dirty}<span class="file-dirty" role="img" aria-label="Modified" title="Modified">•</span>{/if}
  <span class="file-size" title={note}>{note}</span>
  {#if onrefresh}<RefreshButton disabled={refreshing} onclick={onrefresh} />{/if}
</div>

<style>
  .file-path { min-width:0; display:flex; align-items:center; gap:6px; }
  .file-name { flex:1; min-width:0; padding-left:6px; overflow:hidden; text-overflow:ellipsis; font-weight:600; }
  .file-size { flex:none; max-width:45%; overflow:hidden; text-overflow:ellipsis; color:var(--dim); }
  .file-dirty { flex:none; color:var(--work); }
</style>
