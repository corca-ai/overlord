<script lang="ts">
  import { observeVisible } from './flip-observers';
  import claude from '../vendor/lobe-icons-5034719d/claude.svg?url';
  import codex from '../vendor/lobe-icons-5034719d/codex.svg?url';
  import pi from '../vendor/lobe-icons-5034719d/pi.svg?url';
  import agy from '../vendor/lobe-icons-5034719d/antigravity.svg?url';
  import go from '../vendor/lobe-icons-5034719d/opencode.svg?url';
  let { agent, account, working = false }: { agent: string; account?: number | undefined; working?: boolean } = $props();
  const icons: Readonly<Record<string,{name:string;src:string}>> = {
    claude:{name:'Claude Code',src:claude}, codex:{name:'Codex',src:codex},
    pi:{name:'Pi',src:pi}, agy:{name:'Antigravity',src:agy},
    go:{name:'OpenCode Go',src:go},
  };
  const icon = $derived(icons[agent]);
  const label = $derived(icon ? icon.name + (account ? ` ${account}` : '') : agent);
  let chip = $state<HTMLSpanElement>(), visible = $state(true);
  // A ring that turns out of sight still keeps the compositor awake.
  $effect(() => {
    if (working && chip) return observeVisible(chip, (seen) => { visible = seen; });
    return undefined;
  });
</script>
{#if agent === 'shell'}
  <span class="agent-chip shell" role="img" aria-label="Shell" title="Shell">
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="m4 6 2 2-2 2m4 0h3"/></svg>
  </span>
{:else if icon}
  <span class="agent-chip {agent}" class:working class:away={!visible} bind:this={chip} role="img" aria-label={label} title={label}>
    <span class="mark" style:--logo={`url("${icon.src}")`} aria-hidden="true"></span>
    {#if account}<span class="account" aria-hidden="true">{account}</span>{/if}
  </span>
{:else}
  <span class="unknown" title={agent}>{agent.slice(0,2)}</span>
{/if}
<style>
  .agent-chip { position:relative; z-index:1; display:inline-block; font-size:9px; line-height:12px; padding:1px 0; }
  .agent-chip.working::before {
    content:'';
    position:absolute;
    left:50%;
    top:50%;
    width:18px;
    height:18px;
    border-radius:50%;
    border:1.5px solid oklch(from var(--ind-work) l c h / 0.22);
    border-top-color:var(--ind-work);
    border-right-color:var(--ind-work);
    transform:translate(-50%,-50%);
    pointer-events:none;
    animation:agent-spin 2.2s linear infinite;
  }
  .agent-chip.working.away::before { animation-play-state:paused; }
  @keyframes agent-spin {
    from { transform:translate(-50%,-50%) rotate(0deg); }
    to { transform:translate(-50%,-50%) rotate(360deg); }
  }
  @media (prefers-reduced-motion:reduce) {
    .agent-chip.working::before { animation:none; border-color:var(--ind-work); }
  }
  :global(#listpane) .agent-chip.claude { color:var(--agent-claude); }
  :global(#listpane) .agent-chip.codex { color:var(--agent-codex); }
  :global(#listpane) .agent-chip.pi { color:var(--agent-pi); }
  :global(#listpane) .agent-chip.agy { color:var(--agent-agy); }
  .agent-chip.shell { color:var(--dim); }
  .shell svg { vertical-align:-2px; }
  .account { position:absolute; top:-3px; right:-4px; padding:0 1px; background:var(--row-bg,var(--bg)); font:500 8px/9px var(--mono); pointer-events:none; }
  .mark { display:inline-block; width:12px; height:12px; vertical-align:-2px; background:currentColor; -webkit-mask:var(--logo) center / contain no-repeat; mask:var(--logo) center / contain no-repeat; }
  .unknown { font-size:10px; }
</style>
