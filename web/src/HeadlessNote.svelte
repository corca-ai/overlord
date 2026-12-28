<script lang="ts">
  // Stands where a terminal has nothing to show, since its agent writes elsewhere
  // (`codex exec … >log`). What it does is known from the agent's own files.
  import AgentIcon from './AgentIcon.svelte';
  import { agentLine, plainPreview } from './format';
  import type { Session } from './protocol';

  let { session }: { session: Session } = $props();
  const request = $derived(plainPreview(session.latestRequest));
  const said = $derived(plainPreview(session.latestResponse));
  // Told apart from what it said last, which is the same line once it is done.
  const doing = $derived(agentLine({ ...session, latestResponse: '' }, true).text);
</script>

<div class="headless" role="note" aria-label="Running without a screen">
  <p class="title"><AgentIcon agent={session.agent} working={session.state === 'working'} /> Running without a screen</p>
  <p class="why">Its output goes to a file or another program, not to this terminal.{request || said || doing ? ' From its own log:' : ''}</p>
  {#if request}<p class="request">{request}</p>{/if}
  {#if said}<p class="said">{said}</p>{/if}
  {#if doing}<p>{doing}</p>{/if}
</div>

<style>
  /* Swipes and taps are for the terminal below. */
  .headless { position:absolute; inset:0; display:flex; flex-direction:column; justify-content:center; gap:10px; width:min(100%,560px); margin:auto; padding:16px; overflow:hidden; pointer-events:none; color:var(--fg-muted); font-size:calc(13px * var(--ui-scale, 1)); line-height:1.5; }
  p { margin:0; overflow-wrap:anywhere; }
  .title { display:flex; align-items:center; gap:8px; color:var(--fg); font-weight:600; }
  .why { color:var(--dim); }
  .request, .said { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:4; line-clamp:4; overflow:hidden; }
  .said { color:var(--fg); -webkit-line-clamp:8; line-clamp:8; }
</style>
