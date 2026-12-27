<script lang="ts">
  // The load of every machine in one place, for a list that is not grouped by machine.
  // Laid out like the quotas above it: one heading, then an icon and a name per line.
  import MachineStats from './MachineStats.svelte';
  import type { Metrics } from './metrics';

  interface Machine { name: string; online: boolean; metrics: Metrics | null; notice: string }
  // `columns`: the grid of the quotas above, whose last four tracks the figures stand in.
  let { machines, now, columns = '', divided = false }: { machines: readonly Machine[]; now: number; columns?: string; divided?: boolean } = $props();
</script>

<div class="machines" class:divided style:--quota-columns={columns || null} role="group" aria-label="Machines">
  <div class="line headings" aria-hidden="true"><span></span><span>cpu</span><span>gpu</span><span>mem</span><span>ssd</span></div>
  {#each machines as machine (machine.name)}
    <div class="line" class:offline={!machine.online} title={machine.online ? machine.name : machine.notice}>
      <span class="label">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 5h14a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM2 19.5h20" /></svg>
        <span class="name">{machine.name}</span>
      </span>
      <span class="stats"><MachineStats {now} metrics={machine.metrics} stale={!machine.online} labels={false} /></span>
    </div>
  {/each}
</div>

<style>
  .machines { --stat-height:16px; flex:none; padding:6px calc(var(--sr) + 7px) 8px calc(var(--sl) + 8px); color:var(--dim); font-family:-apple-system,BlinkMacSystemFont,system-ui,'Segoe UI',sans-serif; font-size:calc(11px * var(--ui-scale, 1)); line-height:calc(20px * var(--ui-scale, 1)); }
  .divided { border-top:1px solid var(--line); }
  .line { display:grid; grid-template-columns:var(--quota-columns,110px repeat(4,minmax(0,1fr))); align-items:center; min-width:0; padding:1px 0; white-space:nowrap; }
  .headings { padding:0; font-size:calc(9px * var(--ui-scale, 1)); }
  .label { display:flex; align-items:center; gap:6px; min-width:0; padding-right:9px; color:var(--fg-muted); }
  svg { flex:none; width:12px; height:12px; }
  .name { min-width:0; overflow:hidden; text-overflow:ellipsis; }
  .stats { grid-column:2 / -1; min-width:0; display:grid; grid-template-columns:repeat(4,minmax(0,1fr)); }
  .stats > :global(*) { margin-right:8px; }
  .stats > :global(:last-child) { margin-right:0; }
  .offline .label { color:var(--dim); }
  :global([data-side='compact']) .machines { --quota-columns:56px repeat(4,minmax(0,1fr)); padding:6px 7px 6px 6px; }
  :global([data-side='compact']) .label { gap:4px; padding-right:4px; }
  :global([data-side='compact']) .stats > :global(*) { margin-right:4px; }
</style>
