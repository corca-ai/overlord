<script lang="ts">
  // Stands where a terminal has nothing to show, since its agent writes elsewhere
  // (`codex exec … >log`). What it says and does is known from the agent's own files.
  import AgentIcon from './AgentIcon.svelte';
  import { AgentLog } from './agent-log.svelte.ts';
  import { agentLine, clock, plainPreview } from './format';
  import type { Session } from './protocol';

  interface Props { url: string; pane: string; session: Session; active: boolean; /** Brings up the keyboard, if the page has one. */ onkeyboard?: (() => void) | undefined }
  let { url, pane, session, active, onkeyboard }: Props = $props();
  const log = new AgentLog(() => url, () => pane);
  // The session list is streamed anyway; it changes with what the agent does.
  const change = $derived([session.state, session.activity, session.latestRequest, session.latestResponse].join('\n'));
  $effect(() => { void change; if (active) void log.refresh(); });

  const request = $derived(plainPreview(session.latestRequest));
  const said = $derived(plainPreview(session.latestResponse));
  // Told apart from what it said last, which is the same line once it is done.
  const doing = $derived(agentLine({ ...session, latestResponse: '' }, true).text);

  /** The request that is shown in full. */
  let whole = $state('');

  /** The list hangs from its end, so its scroll position is 0 there and negative above. */
  function scrolled(e: Event): void {
    const node = e.currentTarget as HTMLElement;
    log.follow(node.scrollTop > -40);
    if (node.scrollHeight - node.clientHeight + node.scrollTop < 200) void log.earlier();
  }
  /** Scrolling here is not for the terminal below. Sideways swipes are taken before they get here. */
  function keepEvents(node: HTMLElement): void {
    for (const name of ['pointerdown', 'wheel']) node.addEventListener(name, (e) => { e.stopPropagation(); }, { passive: true });
  }
</script>

<div class="headless" role="region" aria-label="Running without a screen" use:keepEvents>
  <p class="title">
    <AgentIcon agent={session.agent} working={session.state === 'working'} />
    <span title="Its output goes to a file or another program, not to this terminal. This is its own log.">Running without a screen</span>
    {#if onkeyboard}<button type="button" class="link-btn" onclick={onkeyboard}>Keyboard</button>{/if}
  </p>
  {#if log.entries.length}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolled region has to be reachable by keys) -->
    <div class="scroll" role="log" aria-label="Agent log" tabindex="0" onscroll={scrolled}>
      <div class="entries">
        {#if log.more}<button type="button" class="link-btn earlier" onclick={() => { void log.earlier(); }}>Earlier</button>{/if}
        {#each log.entries as entry (entry.key)}
          <div class="entry {entry.kind}" class:failed={log.hasFailed(entry)}>
            <time title={entry.at ? clock(entry.at) : undefined}>{entry.at ? clock(entry.at).slice(-5) : ''}</time>
            <p class:cut={entry.kind === 'user' && entry.key !== whole}>{plainPreview(entry.text)}{#if log.hasFailed(entry)}<strong>{' failed'}</strong>{/if}</p>
            {#if entry.kind === 'user' && entry.text.length > 240}<button type="button" class="link-btn" onclick={() => { whole = entry.key === whole ? '' : entry.key; }}>{entry.key === whole ? 'Less' : 'More'}</button>{/if}
          </div>
        {/each}
      </div>
    </div>
  {:else if log.missing}
    <div class="note">
      {#if request}<p class="request">{request}</p>{/if}
      {#if said}<p class="said">{said}</p>{/if}
      {#if doing}<p>{doing}</p>{/if}
    </div>
  {/if}
</div>

<style>
  /* Above the input that covers the terminal and takes every touch. */
  .headless { position:absolute; inset:0; z-index:2; display:flex; flex-direction:column; background:var(--ground); color:var(--fg-muted); font-size:calc(13px * var(--ui-scale, 1)); line-height:1.5; }
  p { margin:0; overflow-wrap:anywhere; }
  .title { display:flex; flex:none; align-items:center; gap:8px; padding:8px 16px; color:var(--dim); }
  .link-btn { padding:4px 8px; border:0; background:none; color:var(--fg-muted); font:inherit; cursor:pointer; }
  .title .link-btn { margin-left:auto; }
  /* Turned around, it stays at its end as it grows, and where it is as earlier entries come. */
  .scroll { display:flex; flex:1; flex-direction:column-reverse; min-height:0; overflow-y:auto; overscroll-behavior:contain; touch-action:pan-y; }
  .entries { width:min(100%, 760px); margin:0 auto auto; padding:0 16px 16px; }
  /* Held in place, it would stay in sight and ask for ever more. */
  .earlier { display:block; margin:0 auto; overflow-anchor:none; }
  .entry { display:flex; gap:10px; padding:2px 0; content-visibility:auto; contain-intrinsic-size:auto 24px; }
  time { flex:none; min-width:5ch; color:var(--dim); font-variant-numeric:tabular-nums; }
  .text, .user { padding:6px 0; color:var(--fg); }
  .text p, .user p { white-space:pre-wrap; }
  .user p { flex:1; font-weight:600; }
  .user .link-btn { align-self:flex-end; }
  .cut { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:4; line-clamp:4; overflow:hidden; }
  .tool p { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .failed strong { color:var(--err); font-weight:600; }
  .note { display:flex; flex-direction:column; gap:10px; width:min(100%, 560px); margin:auto; padding:16px; }
  .request, .said { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:4; line-clamp:4; overflow:hidden; }
  .said { color:var(--fg); -webkit-line-clamp:8; line-clamp:8; }
</style>
