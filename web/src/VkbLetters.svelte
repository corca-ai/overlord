<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Typist } from './typist.svelte.ts';
  import VkbDonut from './VkbDonut.svelte';
  import VkbKey from './VkbKey.svelte';

  interface Props {
    typist: Typist;
    disabled: boolean;
    shiftKey: Snippet;
    bsKey: Snippet;
  }
  let { typist, disabled, shiftKey, bsKey }: Props = $props();
</script>

<!-- A key stays the same button when its letter changes, since a finger may still be on it. -->
<div class="vkb-letters" class:vkb-hidden={typist.mode !== 'text'}>
  <div class="vkb-row vkb-stagger-1">
    {#each typist.rows[0] ?? [] as key, i (i)}
      <VkbKey id={`0-${i}`} keySpec={key} scrollTarget={null} chars={typist.chars} {disabled} />
    {/each}
  </div>
  <div class="vkb-row vkb-stagger-2">
    {#each typist.rows[1] ?? [] as key, i (i)}
      <VkbKey id={`1-${i}`} keySpec={key} scrollTarget={null} chars={typist.chars} {disabled} />
    {/each}
  </div>
  <div class="vkb-row vkb-stagger-3">
    {@render shiftKey()}
    {#each typist.rows[2] ?? [] as key, i (i)}
      <VkbKey id={`2-${i}`} keySpec={key} scrollTarget={null} extraClass="vkb-row3-key" chars={typist.chars} {disabled} />
    {/each}
    {@render bsKey()}
  </div>
  <VkbDonut pad={typist.arrows} {disabled} />
</div>
