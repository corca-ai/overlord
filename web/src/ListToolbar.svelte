<script lang="ts">
  /** `wide`: pinned under the list. `rail`: beside a terminal, on a strip, with a way back to the full list. */
  import type { Grouping } from './tree-order';
  interface Props { wide: boolean; rail: boolean; aboveKeyboard: boolean; settingsOpen: boolean; grouping: Grouping; ongroup: (by: Grouping) => void; onsettings: () => void; onhome: () => void }
  let { wide, rail, aboveKeyboard, settingsOpen, grouping, ongroup, onsettings, onhome }: Props = $props();
  const GROUPINGS: { by: Grouping; label: string; icon: string }[] = [
    { by: 'machine', label: 'Machine', icon: 'M5 5h14a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM2 19.5h20' },
    { by: 'project', label: 'Project', icon: 'M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z' },
  ];
</script>

<div class="list-toolbar" class:pinned={wide} class:above-keyboard={aboveKeyboard} class:rail-stack={rail} role="toolbar" aria-label="List tools">
  <button type="button" class="list-tool" class:active={settingsOpen} aria-label="Settings" title="Settings" onclick={onsettings}>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="12" cy="12" r="3"/>
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
    </svg>
  </button>
  <div class="group-switch" role="radiogroup" aria-label="Group the list by">
    {#each GROUPINGS as { by, label, icon } (by)}
      <button type="button" role="radio" aria-checked={grouping === by} class:active={grouping === by} aria-label="Group by {by}" title="Group by {by}" onclick={() => { ongroup(by); }}>
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={icon}/></svg>
        <span>{label}</span>
      </button>
    {/each}
  </div>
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
  .list-toolbar { container-type:inline-size; flex:none; display:flex; flex-wrap:wrap; align-items:center; justify-content:center; gap:8px; margin-top:8px; padding:5px 0; border-top:1px solid var(--line); }
  .list-toolbar.pinned { margin-top:0; padding:5px var(--sr) max(5px, var(--sb)) var(--sl); background:var(--bg); }
  /* The keyboard lies over the home indicator, which then needs no room here. */
  .list-toolbar.pinned.above-keyboard, :global(body.kb) .list-toolbar.pinned { padding-bottom:5px; }
  .list-toolbar.rail-stack { flex-flow:column; gap:6px; padding:6px 0; }
  .list-tool { width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:var(--r-control); background:var(--row); box-shadow:var(--raised); color:var(--dim); }
  .list-tool.active { background:var(--accent-wash); color:var(--work); }
  .list-tool:active { background:var(--surface-hi); color:var(--fg); }
  .group-switch { display:flex; gap:2px; padding:2px; border-radius:var(--r-panel); background:var(--sunken); box-shadow:inset 0 0 0 1px var(--line); }
  .group-switch button { min-width:28px; height:24px; display:flex; align-items:center; justify-content:center; gap:5px; padding:0 9px; border-radius:var(--r-control); background:transparent; color:var(--dim); font-size:calc(12px * var(--ui-scale, 1)); line-height:1; }
  .group-switch button.active { background:var(--accent-wash); color:var(--work); box-shadow:var(--raised); }
  /* A strip has room for the icons only, one above the other. */
  @container (max-width: 230px) { .group-switch button { padding:0; } .group-switch span { display:none; } }
  @container (max-width: 110px) { .group-switch { flex-direction:column; } }
</style>
