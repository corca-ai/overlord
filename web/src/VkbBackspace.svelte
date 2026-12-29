<script lang="ts">
  import type { TapKey } from './tap-key.svelte.ts';
  import { grab } from './vkb-touch';

  interface Props {
    disabled: boolean;
    key: TapKey;
    extraClass?: string;
  }
  let { disabled, key, extraClass = 'vkb-bs' }: Props = $props();
</script>

<button
  type="button"
  class={`vkb-key vkb-mod ${extraClass}`}
  class:active={key.active}
  aria-label="Backspace"
  {disabled}
  onpointerdown={(e) => { if (grab(e, disabled)) key.down(e); }}
  onpointermove={(e) => { if (key.move(e)) e.preventDefault(); }}
  onpointerup={(e) => { if (key.up(e)) e.preventDefault(); }}
  onpointercancel={(e) => { key.cancel(e); }}
  onlostpointercapture={(e) => { key.cancel(e); }}
>
  <span>⌫</span>
  {#if key.popped}
    <span class="vkb-pop vkb-pop-stack vkb-pop-right" aria-hidden="true">
      <span class="vkb-alt vkb-alt-text sel">⌫</span>
    </span>
  {/if}
</button>
