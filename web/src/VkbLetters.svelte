<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Direction } from './direction-pad';
  import type { KeySpec } from './vkb-symbols';
  import VkbDonut from './VkbDonut.svelte';
  import VkbKey, { type CharHandlers, type CharVisualState } from './VkbKey.svelte';

  interface Props {
    hidden: boolean;
    rows: readonly (readonly KeySpec[])[];
    shiftActive: boolean;
    charState: CharVisualState;
    charHandlers: CharHandlers;
    disabled: boolean;
    nubHudOpen?: boolean;
    onarrow: (dir: Direction) => unknown;
    shiftKey: Snippet;
    bsKey: Snippet;
  }

  let {
    hidden,
    rows,
    shiftActive,
    charState,
    charHandlers,
    disabled,
    nubHudOpen = $bindable(false),
    onarrow,
    shiftKey,
    bsKey,
  }: Props = $props();

  let donutRef = $state<VkbDonut>();

  export function isNearNub(e: PointerEvent, key: KeySpec, keyHeight: number): boolean {
    return donutRef?.isNear(e, key, keyHeight) ?? false;
  }

  export function showNubHud(): void {
    donutRef?.showHud();
  }

  export function moveNubFromChar(opts: {
    dx: number;
    dy: number;
    prevDir: Direction | null;
    keyHeight: number;
    alreadyNub: boolean;
    getDir: () => Direction | null;
  }): { engaged: boolean; dir: Direction | null } {
    return donutRef?.moveFromChar(opts) ?? { engaged: false, dir: opts.prevDir };
  }

  export function clearNub(): void {
    donutRef?.clear();
  }
</script>

<div class="vkb-letters" class:vkb-hidden={hidden}>
  <div class="vkb-row vkb-stagger-1">
    {#each rows[0] ?? [] as key, i (key.label + i)}
      <VkbKey id={`0-${i}`} keySpec={key} scrollTarget={null} {shiftActive} {charState} {charHandlers} {disabled} />
    {/each}
  </div>
  <div class="vkb-row vkb-stagger-2">
    {#each rows[1] ?? [] as key, i (key.label + i)}
      <VkbKey id={`1-${i}`} keySpec={key} scrollTarget={null} {shiftActive} {charState} {charHandlers} {disabled} />
    {/each}
  </div>
  <div class="vkb-row vkb-stagger-3">
    {@render shiftKey()}
    {#each rows[2] ?? [] as key, i (key.label + i)}
      <VkbKey id={`2-${i}`} keySpec={key} scrollTarget={null} extraClass="vkb-row3-key" {shiftActive} {charState} {charHandlers} {disabled} />
    {/each}
    {@render bsKey()}
  </div>
  <VkbDonut bind:this={donutRef} {disabled} bind:hudOpen={nubHudOpen} {onarrow} />
</div>
