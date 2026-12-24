<script lang="ts">
  /** `wide`: pinned under the list. `rail`: beside a terminal, on a strip, with a way back to the full list. */
  interface Props { wide: boolean; rail: boolean; settingsOpen: boolean; onsettings: () => void; onhome: () => void }
  let { wide, rail, settingsOpen, onsettings, onhome }: Props = $props();
</script>

<div class="list-toolbar" class:pinned={wide} class:rail-stack={rail} role="toolbar" aria-label="List tools">
  <button type="button" class="list-tool" class:active={settingsOpen} aria-label="Settings" title="Settings" onclick={onsettings}>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="12" cy="12" r="3"/>
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
    </svg>
  </button>
  {#if rail}
    <button type="button" class="list-tool" aria-label="Home" title="Home" onclick={onhome}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 10.5 12 3l9 7.5"/>
        <path d="M5 9.5V20a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9.5"/>
      </svg>
    </button>
  {/if}
</div>

<style>
  .list-toolbar { flex:none; display:flex; align-items:center; justify-content:center; gap:8px; margin-top:8px; padding:5px 0; border-top:1px solid var(--line); }
  .list-toolbar.pinned { margin-top:0; padding:5px var(--sr) max(5px, var(--sb)) var(--sl); background:var(--bg); }
  .list-toolbar.rail-stack { flex-direction:column; gap:6px; padding:6px 0; }
  .list-tool { width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:var(--r-control); background:var(--row); box-shadow:var(--raised); color:var(--dim); }
  .list-tool.active { background:var(--accent-wash); color:var(--work); }
  .list-tool:active { background:var(--surface-hi); color:var(--fg); }
</style>
