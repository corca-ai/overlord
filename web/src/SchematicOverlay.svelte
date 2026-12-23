<script lang="ts">
  import type { SimulatedPane, SimulatedWindow } from './pane-drop';

  interface Props {
    sim: { windows: SimulatedWindow[]; panes: SimulatedPane[] };
    host: string;
  }

  let { sim, host }: Props = $props();
</script>

<div class="schematic-overlay" aria-hidden="true">
  {#each sim.windows as win (win.key)}
    <div class="window-frame" data-schematic-win={win.key}
      class:target-inside={win.isTarget}
      class:new-win={win.isNew}
      style:top={`${win.topPx + 2}px`}
      style:height={`${Math.max(20, win.heightPx - 4)}px`}>
      <span class="win-tag">{win.isNew ? '+W' : `W${win.index}`}</span>
    </div>
  {/each}
  {#each sim.panes as p (p.pane)}
    <div class="pane-slot" data-schematic-id={`${host}|${p.pane}`}
      data-schematic-win={sim.windows.find(w => p.topPx >= w.topPx && p.topPx < w.topPx + w.heightPx)?.key}
      class:is-source={p.isSource}
      class:multi={p.multi}
      style:left={`calc(28px + (100% - 32px) * ${p.leftPct / 100})`}
      style:width={`calc((100% - 32px) * ${p.widthPct / 100} - 4px)`}
      style:top={`${p.topPx + 5}px`}
      style:height={`${Math.max(16, p.heightPx - 10)}px`}>
      <span class="pane-tag">P{p.paneIndex}</span>
      <span class="pane-info">
        <span class="pane-proj">{p.proj}</span>
        <span class="pane-agent">{p.agent}</span>
      </span>
    </div>
  {/each}
</div>

<style>
  .schematic-overlay { position:absolute; top:0; bottom:0; left:var(--msg-left, 0px); right:6px; z-index:4; pointer-events:none; animation:schematic-in 180ms cubic-bezier(0.22, 1, 0.36, 1); }
  @keyframes schematic-in {
    from { opacity:0; transform:scale(0.985); }
    to { opacity:1; transform:scale(1); }
  }
  @media (prefers-reduced-motion:reduce) {
    .schematic-overlay { animation:none; }
  }
  .window-frame { position:absolute; left:0; right:0; display:flex; align-items:center; padding-left:6px; border:1px solid oklch(from var(--line-strong) l c h / 0.85); border-radius:5px; background:oklch(from var(--row) l c h / 0.96); transition:top 180ms cubic-bezier(0.22, 1, 0.36, 1),height 180ms cubic-bezier(0.22, 1, 0.36, 1),border-color 140ms ease,background 140ms ease; }
  .window-frame.target-inside { border-color:var(--work); background:oklch(from var(--accent-wash) l c h / 0.96); }
  .window-frame.new-win { border-style:dashed; border-color:var(--work); background:oklch(from var(--accent-wash) l c h / 0.92); }
  .win-tag { flex:none; min-width:20px; font:600 10px/1 var(--mono); color:var(--fg-muted); letter-spacing:.02em; }
  .window-frame.new-win .win-tag { color:var(--work); }
  .pane-slot { position:absolute; display:flex; align-items:center; gap:6px; padding:0 7px; border:1px solid oklch(from var(--line-strong) l c h / 0.9); border-radius:3px; background:oklch(from var(--surface) l c h / 0.96); font:11px/1 var(--mono); color:var(--fg); overflow:hidden; transition:left 180ms cubic-bezier(0.22, 1, 0.36, 1),top 180ms cubic-bezier(0.22, 1, 0.36, 1),width 180ms cubic-bezier(0.22, 1, 0.36, 1),height 180ms cubic-bezier(0.22, 1, 0.36, 1),border-color 140ms ease,background 140ms ease; }
  .pane-slot.multi { flex-direction:column; justify-content:center; align-items:flex-start; gap:4px; padding:4px 7px; }
  .pane-slot.is-source { border-style:dashed; border-color:var(--work); background:oklch(from var(--accent-bg) l c h / 0.45); box-shadow:inset 0 0 0 1px oklch(from var(--work) l c h / 0.25); }
  .pane-info { display:flex; align-items:baseline; gap:6px; min-width:0; max-width:100%; overflow:hidden; }
  .pane-slot.multi .pane-info { flex-direction:column; gap:2px; }
  .pane-tag { flex:none; padding:2px 5px; border-radius:2px; background:var(--surface-press); color:var(--fg); font:600 10px/1 var(--mono); }
  .pane-slot.is-source .pane-tag { background:var(--accent-strong); color:var(--on-solid); }
  .pane-agent { flex:none; color:var(--dim); font-size:10px; }
  .pane-proj { min-width:0; max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--fg-muted); font-size:11px; }
</style>
