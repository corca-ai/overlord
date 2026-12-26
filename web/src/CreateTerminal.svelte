<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { untrack } from 'svelte';
  import type { Session } from './protocol';
  import { errorMessage } from './protocol';
  import { base } from './format';
  import { isCoarsePointer } from './dom-guards';
  let { host, kind, panes, basis, inline = false, onclose, oncreate }: { host: string; kind: 'window' | 'pane'; panes: Session[]; basis: Session | null; inline?: boolean; onclose: () => void;
    oncreate: (options: { request_id: string; kind: 'window' | 'pane'; target: string | null; cwd: string }) => Promise<void> } = $props();
  let target = $state(untrack(() => basis?.pane ?? panes[0]?.pane ?? '')), cwd = $state(untrack(() => basis?.cwd ?? panes[0]?.cwd ?? '~'));
  const choices = $derived.by(() => {
    if (kind === 'pane') return panes;
    const sessions = new Map<string, Session>();
    for (const pane of panes) if (!sessions.has(pane.tmuxSession) || pane.pane === basis?.pane) sessions.set(pane.tmuxSession, pane);
    return [...sessions.values()];
  });
  let session = '';
  // A pane may close meanwhile. Another one is not what was meant, but for a new window any of the session is.
  $effect(() => {
    const chosen = choices.find((p) => p.pane === target) ?? (session ? choices.find((p) => kind === 'window' && p.tmuxSession === session) : choices[0]);
    target = chosen?.pane ?? '';
    session = chosen?.tmuxSession ?? session;
  });
  const lacksTarget = $derived(!target && panes.length > 0);
  function uuid(): string {
    if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
    const b = crypto.getRandomValues(new Uint8Array(16));
    b[6] = (b[6]! & 0x0f) | 0x40;
    b[8] = (b[8]! & 0x3f) | 0x80;
    const hex = [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  }
  let pending = $state(false), error = $state('');
  let requestId = uuid(), previous = '';
  const title = $derived(kind === 'window' ? 'New window' : 'New pane');
  // Nothing outside a modal dialog can be pressed, and Overlord's keyboard has to be.
  const beside = untrack(() => !inline && isCoarsePointer());
  function modal(node: HTMLDialogElement): void {
    if (inline) { node.show(); return; }
    if (beside) node.show(); else node.showModal();
    node.querySelector<HTMLButtonElement>('button[type="submit"]')?.focus({ preventScroll: true });
  }
  async function submit(e: SubmitEvent): Promise<void> {
    e.preventDefault(); if (pending || lacksTarget) return;
    const key = JSON.stringify({ target, cwd });
    if (previous && previous !== key) requestId = uuid();
    previous = key; pending = true; error = '';
    try { await oncreate({ request_id: requestId, kind, target: target || null, cwd }); }
    catch (e) { error = errorMessage(e); }
    finally { pending = false; }
  }
</script>
{#if beside}<div class="scrim"></div>{/if}
<dialog class="create-terminal" class:inline class:beside use:modal aria-labelledby="create-title" oncancel={(e) => { e.preventDefault(); if (!pending) onclose(); }}
  onkeydown={(e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); if (!pending) onclose(); }
    else if (e.key === 'Enter' && !e.isComposing && !(e.target instanceof HTMLButtonElement)) { e.preventDefault(); e.currentTarget.querySelector('form')?.requestSubmit(); }
  }}>
  <form onsubmit={submit}>
    <header><h2 id="create-title">{title}</h2><span>{host}</span><button type="button" aria-label="Close" disabled={pending} onclick={onclose}><CloseIcon /></button></header>
    {#if panes.length}
      <label>{kind === 'window' ? 'Session' : 'Split after'}
        <select bind:value={target} disabled={pending} onchange={() => { cwd = panes.find(p => p.pane === target)?.cwd ?? ''; }}>
          {#each choices as pane (pane.pane)}
            <option value={pane.pane}>{kind === 'window' ? pane.tmuxSession : `${pane.tmuxSession}:${pane.windowIndex}.${pane.paneIndex} · ${base(pane.cwd) || '/'}`}</option>
          {/each}
        </select>
      </label>
    {:else}<p>A tmux session named “overlord” will be created.</p>{/if}
    <label>Directory<input aria-label="Directory" bind:value={cwd} placeholder="Inherit directory" disabled={pending} autocapitalize="off" autocomplete="off" spellcheck="false" /></label>
    <p>Opens your default tmux shell.{kind === 'pane' ? ' Panes use equal columns; four or more use a tiled layout.' : ''}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <footer><button type="button" disabled={pending} onclick={onclose}>Cancel</button><button class="primary" type="submit" disabled={pending || lacksTarget}>{pending ? 'Creating…' : title}</button></footer>
  </form>
</dialog>
<style>
  dialog { position:fixed; top:var(--app-top,0px); bottom:calc(100% - var(--app-top,0px) - var(--app-height,100dvh)); width:min(420px,calc(100% - 24px)); max-height:calc(var(--app-height,100dvh) - 24px); margin:auto; padding:18px; border:1px solid var(--line-strong); border-radius:var(--r-panel); background:var(--bg); color:var(--fg); font-family:var(--mono); font-size:calc(13px * var(--ui-scale, 1)); line-height:1.5; box-sizing:border-box; }
  dialog.inline { position:absolute; inset:16px; width:auto; max-height:calc(100% - 32px); margin:auto; }
  dialog::backdrop { background:var(--scrim); }
  .scrim { position:fixed; inset:0; z-index:200; background:var(--scrim); }
  dialog.beside { z-index:201; }
  :global(.field-typing) .scrim { position:absolute; }
  :global(.field-typing) dialog.beside { position:absolute; top:0; bottom:0; max-height:calc(100% - 24px); }
  header { display:flex; align-items:center; gap:12px; margin-bottom:16px; }
  h2 { font-family:var(--mono); font-weight:500; font-size:calc(17px * var(--ui-scale, 1)); line-height:1.3; margin:0; }
  header span { color:var(--dim); } header button { margin-left:auto; }
  label { display:grid; gap:5px; margin-bottom:14px; }
  input,select { width:100%; min-width:0; box-sizing:border-box; padding:9px; background:var(--row); border:1px solid var(--line-strong); border-radius:var(--r-control); color:var(--fg); font-family:var(--mono); font-size:max(16px, calc(16px * var(--ui-scale, 1))); line-height:1.3; }
  p { color:var(--dim); margin:8px 0 16px; font-size:calc(11px * var(--ui-scale, 1)); }
  .error { color:var(--err-fg); white-space:pre-wrap; }
  footer { display:flex; justify-content:flex-end; gap:8px; }
  button { padding:9px 13px; border:0; border-radius:var(--r-control); background:var(--surface-hi); box-shadow:var(--raised); color:var(--fg); font-family:var(--mono); font-size:calc(13px * var(--ui-scale, 1)); line-height:1.2; }
  .primary { background:var(--accent-bg); color:var(--accent-fg); } button:disabled { opacity:.45; }
  @media(max-width:600px) { dialog { margin:auto 0 0; width:100%; border-radius:var(--r-panel) var(--r-panel) 0 0; padding-bottom:max(18px,env(safe-area-inset-bottom)); } }
  :global(body.kb) dialog { padding-bottom:18px; }
</style>
