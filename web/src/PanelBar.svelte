<script lang="ts">
  // The one toolbar of the side panel, under a list as under a file, so that nothing moves from one
  // to the other: where this is and how to read it again, then the lists, what can be done with the
  // open file, and the panel itself.
  import type { Snippet } from 'svelte';
  import CloseIcon from './CloseIcon.svelte';
  import PanelExpand from './PanelExpand.svelte';
  import type { DrawerRoute } from './route';
  type Tab = DrawerRoute['tab'];
  interface Props {
    /** A `FilePath`. */
    path: Snippet;
    /** For the open file: another view of it first, then what works on its content, its path last. */
    actions?: Snippet;
    /** The list that is shown, or that the open file belongs to. */
    tab: Tab;
    /** Without it there are no lists to go to. */
    ontab?: ((tab: Tab) => void) | undefined;
    changes?: number;
    full: boolean;
    onfull?: ((full: boolean) => void) | undefined;
    onclose: () => void;
  }
  let { path, actions, tab, ontab, changes = 0, full, onfull, onclose }: Props = $props();
  const TABS: { to: Tab; label: string; title: string; icon: string }[] = [
    { to: 'files', label: 'Files', title: 'Files of the project', icon: 'M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z' },
    { to: 'changes', label: 'Changes', title: 'Changes in Git', icon: 'M12 4v10M7 9h10M7 19h10' },
  ];
</script>

<footer class="panel-bar">
  <div class="rows">
    <div class="where">{@render path()}</div>
    {#if ontab}
      <div class="lists" role="tablist" aria-label="Lists">
        {#each TABS as { to, label, title, icon } (to)}
          <button type="button" role="tab" aria-selected={tab === to} class:active={tab === to} aria-label={label} {title} onclick={() => { ontab(to); }}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={icon}/></svg>
            {#if to === 'changes' && changes}<span class="count">{changes > 99 ? '99+' : changes}</span>{/if}
          </button>
        {/each}
      </div>
    {/if}
    <div class="actions">{@render actions?.()}</div>
    <div class="panel">
      {#if onfull}<PanelExpand {full} {onfull} />{/if}
      <button type="button" class="icon-btn" aria-label="Close" title="Close (Esc)" onclick={onclose}><CloseIcon /></button>
    </div>
  </div>
</footer>

<style>
  .panel-bar { position:relative; z-index:2; flex:none; padding:5px calc(var(--sr) + 8px) max(5px, var(--sb)) calc(var(--sl) + 8px); border-top:1px solid var(--line); white-space:nowrap; }
  :global(.vkb-shown) > .panel-bar { padding-bottom:5px; }
  .rows { display:grid; grid-template:'where where where' auto 'lists actions panel' auto / auto minmax(0, 1fr) auto; align-items:center; gap:6px 10px; }
  .where { grid-area:where; min-width:0; }
  .lists { grid-area:lists; display:flex; gap:2px; border-radius:var(--r-control); background:var(--sunken); box-shadow:inset 0 0 0 1px var(--line); }
  .lists button { position:relative; width:32px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:var(--r-control); color:var(--dim); }
  .lists button.active { background:var(--accent-wash); color:var(--work); box-shadow:var(--raised); }
  .count { position:absolute; top:1px; right:1px; min-width:13px; padding:2px 3px; border-radius:var(--r-pill); background:var(--accent-solid); color:var(--on-solid); font-size:calc(9px * var(--ui-scale, 1)); line-height:1; text-align:center; }
  .actions { grid-area:actions; min-width:0; display:flex; gap:6px; }
  .panel { grid-area:panel; display:flex; gap:6px; }
  /* Rather a little narrower than on a line of their own. */
  .actions > :global(.icon-btn) { flex:0 1 auto; min-width:0; }
  @media (hover: hover) { .lists button:hover { filter:brightness(1.25); } }
  @media (pointer: coarse) { .lists button { width:44px; height:44px; } .count { top:5px; right:4px; } }
</style>
