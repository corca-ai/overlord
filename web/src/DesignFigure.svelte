<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    title: string;
    id?: string;
    num?: string;
    note?: string;
    span?: 'module' | 'rest' | 'full';
    onfocus?: (() => void) | undefined;
    controls?: Snippet | undefined;
    children: Snippet;
  }

  let { title, id, num = '', note = '', span = 'module', onfocus, controls, children }: Props = $props();
</script>

<!-- Captions are two fixed lines, so specimens in one row always share a top edge. -->
<section {id} class="atlas-figure" class:atlas-full={span === 'full'} class:atlas-rest={span === 'rest'} data-area={id}>
  <header class="atlas-caption">
    <div class="line">
      <h3>{#if num}<span class="atlas-num">{num}</span>{/if}{title}</h3>
      {#if onfocus}<button type="button" class="atlas-btn" aria-label={`Focus ${title}`} onclick={onfocus}>Focus</button>{/if}
    </div>
    <div class="line sub">
      {#if controls}{@render controls()}{:else}<p>{note}</p>{/if}
    </div>
  </header>
  {@render children()}
</section>

<style>
  .atlas-figure {
    min-width: 0;
    scroll-margin-top: calc(var(--bar-h) + 16px);
  }
  .atlas-caption {
    border-top: 1px solid var(--line-strong);
    padding: 8px 0 16px;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 24px;
  }
  .line .atlas-btn {
    margin-right: -8px;
  }
  h3 {
    font-size: 14px;
    line-height: 24px;
    white-space: nowrap;
  }
  h3 .atlas-num {
    width: 4ch;
  }
  .sub {
    justify-content: flex-start;
    font-size: 12px;
    color: var(--dim);
  }
  .sub p {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
