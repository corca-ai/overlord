<script module lang="ts">
  import type { TransitionConfig } from 'svelte/transition';

  export function popFold(_node: Element, { duration = 105 } = {}): TransitionConfig {
    return {
      duration,
      css: (t) => {
        const e = 1 - (1 - t) ** 3;
        return `opacity:${e};translate:0 ${(1 - e) * 10}px;scale:${0.9 + 0.1 * e} ${0.58 + 0.42 * e};`;
      },
    };
  }
</script>

<script lang="ts">
  import type { CharKeys } from './char-keys.svelte.ts';
  import { displayOf, mathGlyph, stackItems, type ScrollTarget } from './vkb-char';
  import type { KeySpec } from './vkb-symbols';
  import { grab, keyHeight } from './vkb-touch';

  interface Props {
    id: string;
    keySpec: KeySpec;
    scrollTarget: ScrollTarget;
    chars: CharKeys;
    disabled: boolean;
    isMath?: boolean;
    extraClass?: string;
    ariaLabel?: string | undefined;
  }

  let {
    id,
    keySpec,
    scrollTarget,
    chars,
    disabled,
    isMath = false,
    extraClass = '',
    ariaLabel,
  }: Props = $props();

  const shiftActive = $derived(chars.typist.shiftActive);
  const charState = $derived(chars.look);
  const pressed = $derived(charState.id === id);
  const popOpen = $derived(charState.popId === id);
  const shifted = $derived(charState.shiftedId === id);
  const down = $derived(charState.downId === id);
  const frontRaw = $derived(displayOf(keySpec, { shiftActive }));
  const topRaw = $derived(displayOf(keySpec, { shiftActive, forceShift: true, altIndex: 0 }));
  const front = $derived(isMath ? mathGlyph(frontRaw) : frontRaw);
  const top = $derived(isMath ? mathGlyph(topRaw) : topRaw);
  const items = $derived(popOpen ? stackItems(keySpec, shiftActive) : []);
  const selIndex = $derived(shifted ? (keySpec.alts ? 1 + charState.altIndex : 1) : 0);
</script>

<button
  type="button"
  class={`vkb-key vkb-cube-key${extraClass ? ` ${extraClass}` : ''}`}
  class:vkb-punct={keySpec.punct}
  class:vkb-multi={!!keySpec.alts}
  class:active={pressed}
  class:swiped={shifted && !down}
  aria-label={ariaLabel}
  {disabled}
  onpointerdown={(e) => { if (grab(e, disabled)) chars.down(e, { id, key: keySpec, scrollTarget }, keyHeight(e)); }}
  onpointermove={(e) => { if (chars.move(e)) e.preventDefault(); }}
  onpointerup={(e) => { if (chars.up(e)) e.preventDefault(); }}
  onpointercancel={(e) => { chars.cancel(e); }}
  onlostpointercapture={(e) => { chars.cancel(e); }}
>
  <span class="vkb-cube" class:rolled={down}>
    <span class="vkb-cube-face vkb-cube-front">
      {#if keySpec.hintText && !shiftActive}
        <span class="vkb-hint vkb-hint-multi" aria-hidden="true">{isMath ? mathGlyph(keySpec.hintText) : keySpec.hintText}</span>
      {:else if keySpec.hint && keySpec.shift && !shiftActive}
        <span class="vkb-hint" aria-hidden="true">{isMath ? mathGlyph(keySpec.shift) : keySpec.shift}</span>
      {/if}
      <span>{front}</span>
    </span>
    <span class="vkb-cube-face vkb-cube-top" aria-hidden="true"><span>{top}</span></span>
  </span>
  {#if popOpen}
    <span class="vkb-pop vkb-pop-stack" transition:popFold aria-hidden="true">
      {#each items as item, ii (item + ii)}
        <span class="vkb-alt" class:sel={selIndex === ii}>{isMath ? mathGlyph(item) : item}</span>
      {/each}
    </span>
  {/if}
</button>
