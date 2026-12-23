<script lang="ts">
  import type { Session } from './protocol';
  import type { DropTarget } from './pane-drop';
  import { base } from './format';

  interface Props {
    phase: 'idle' | 'armed' | 'dragging' | 'settling';
    ghost: { width: number; height: number; dx: number; dy: number; msgLeft: number } | null;
    source: { s: Session } | null;
    preview: DropTarget | null;
    returning: boolean;
    x: number;
    y: number;
    ghostNode?: HTMLDivElement | undefined;
  }

  let { phase, ghost, source, preview, returning, x, y, ghostNode = $bindable<HTMLDivElement | undefined>(undefined) }: Props = $props();
</script>

{#if (phase === 'dragging' || phase === 'settling') && ghost && source}
  <div class="drag-ghost" class:returning class:no-target={!preview} class:pending={phase === 'settling'} inert aria-hidden="true" bind:this={ghostNode}
    style:--msg-left={ghost.msgLeft + 'px'}
    style:width={ghost.width + 'px'} style:height={ghost.height + 'px'}
    style:transform={`translate3d(${x - ghost.dx}px,${y - ghost.dy}px,0)`}>
    <span class="ghost-card">
      <span class="win-tag">W{source.s.windowIndex}</span>
      <span class="pane-tag">P{source.s.paneIndex}</span>
      <span class="pane-agent">{source.s.agent}</span>
      <span class="pane-proj">{base(source.s.cwd)}</span>
    </span>
  </div>
  {#if preview}
    <div class="drag-hint" class:pending={phase === 'settling'} aria-hidden="true"
      style:left={(x - ghost.dx + ghost.width / 2) + 'px'} style:top={Math.max(36, y - ghost.dy - 6) + 'px'}>
      {phase === 'settling' ? (preview.mode === 'swap' ? 'Swapping…' : preview.mode === 'new-window' ? 'Creating window…' : 'Moving…') : preview.label}
    </div>
  {/if}
{/if}
{#if (phase === 'dragging' || phase === 'settling') && preview && preview.mode === 'swap'}
  <div class="drop-indicator swap" class:pending={phase === 'settling'} aria-hidden="true"
    style:left={preview.box.left + 'px'} style:top={preview.box.top + 'px'} style:width={preview.box.width + 'px'} style:height={preview.box.height + 'px'}>
    <span class="drop-badge">SWAP</span>
  </div>
{/if}
<div class="drag-status" role="status" aria-live="polite">{phase === 'armed' ? 'Select another pane to swap. Escape to cancel.' : preview?.label ?? ''}</div>

<style>
  .win-tag { flex:none; min-width:20px; font:600 10px/1 var(--mono); color:var(--fg-muted); letter-spacing:.02em; }
  .pane-tag { flex:none; padding:2px 5px; border-radius:var(--r-mark); background:var(--surface-press); color:var(--fg); font:600 10px/1 var(--mono); }
  .pane-agent { flex:none; color:var(--dim); font-size:10px; }
  .pane-proj { min-width:0; max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--fg-muted); font-size:11px; }
  .drop-indicator { position:fixed; z-index:102; pointer-events:none; color:var(--work); }
  .drop-indicator.swap { background:oklch(from var(--work) l c h / 0.15); box-shadow:inset 3px 0 0 var(--work), inset 0 1px 0 oklch(from var(--work) l c h / 0.45), inset 0 -1px 0 oklch(from var(--work) l c h / 0.45); }
  .drop-badge { position:absolute; right:6px; top:50%; transform:translateY(-50%); padding:1px 5px; background:oklch(from var(--accent-wash) l c h / 0.92); color:var(--accent-fg); font:600 10px/13px var(--mono); letter-spacing:.05em; }
  .drop-indicator.pending { opacity:.7; }
  .drag-hint { position:fixed; z-index:104; pointer-events:none; transform:translate(-50%, -100%); padding:3px 8px; border-radius:var(--r-mark); background:oklch(from var(--accent-wash) l c h / 0.96); color:var(--accent-fg); font:10px/15px var(--mono); white-space:nowrap; box-shadow:0 2px 10px var(--shadow); }
  .drag-hint.pending { opacity:.8; }
  .drag-ghost { position:fixed; left:0; top:0; z-index:100; display:flex; align-items:stretch; pointer-events:none; padding:4px 6px 4px var(--msg-left, 36px); font-family:var(--mono); opacity:.95; will-change:transform; transition:opacity var(--move) var(--glide); }
  .ghost-card { flex:1; min-width:0; display:flex; align-items:center; gap:7px; padding:0 8px; border:1px solid var(--work); border-radius:var(--r-mark); background:oklch(from var(--accent-wash) l c h / 0.96); box-shadow:0 6px 18px var(--shadow); overflow:hidden; }
  .drag-ghost.returning { opacity:.6; }
  .drag-ghost.no-target .ghost-card { border-color:var(--line-strong); background:oklch(from var(--surface) l c h / 0.94); }
  .drag-status { position:fixed; width:1px; height:1px; overflow:hidden; clip-path:inset(50%); white-space:nowrap; }
</style>
