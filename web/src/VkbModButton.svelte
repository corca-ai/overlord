<script lang="ts">
  import type { ModKey } from './mod-key.svelte.ts';
  import { popFold } from './VkbKey.svelte';
  import { grab, keyHeight } from './vkb-touch';

  interface Props {
    key: ModKey;
    label: string;
    ariaLabel: string;
    extraClass?: string;
    on?: boolean;
    ariaPressed?: boolean;
    disabled: boolean;
    hintText?: string;
    hintLang?: boolean;
    topLabel?: string;
    topSmile?: boolean;
    icon?: 'copy' | 'paste' | undefined;
    popAlign?: 'center' | 'left' | 'right';
  }
  let {
    key,
    label,
    ariaLabel,
    extraClass = '',
    on = false,
    ariaPressed,
    disabled,
    hintText,
    hintLang = false,
    topLabel,
    topSmile = false,
    icon,
    popAlign = 'center',
  }: Props = $props();

  const alts = $derived(key.alts);
  const isCube = $derived(Boolean(alts));
</script>

{#snippet smileSvg(strokeWidth: string)}
  <svg class="vkb-smile" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={strokeWidth} stroke-linecap="round">
    <circle cx="12" cy="12" r="9.5" />
    <path d="M8.5 14.5a4.2 4.2 0 0 0 7 0" />
    <circle cx="9" cy="10" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="15" cy="10" r="1.2" fill="currentColor" stroke="none" />
  </svg>
{/snippet}

<button
  type="button"
  class={`vkb-key${isCube ? ' vkb-cube-key' : ''} vkb-mod${extraClass ? ` ${extraClass}` : ''}`}
  class:on
  class:active={key.active}
  aria-label={ariaLabel}
  aria-pressed={ariaPressed}
  {disabled}
  onpointerdown={(e) => { if (grab(e, disabled)) key.down(e, keyHeight(e)); }}
  onpointermove={(e) => { if (key.move(e)) e.preventDefault(); }}
  onpointerup={(e) => { if (key.up(e)) e.preventDefault(); }}
  onpointercancel={(e) => { key.cancel(e); }}
  onlostpointercapture={(e) => { key.cancel(e); }}
>
  {#if isCube}
    <span class="vkb-cube" class:rolled={key.swipedDown}>
      <span class="vkb-cube-face vkb-cube-front">
        {#if !key.menuOpen && hintLang}
          <span class="vkb-hint vkb-hint-lang" aria-hidden="true">
            {@render smileSvg('2.2')}
            <span class="vkb-hint-sigma">Σ</span>
          </span>
        {:else if !key.menuOpen && hintText}
          <span class="vkb-hint vkb-hint-multi" aria-hidden="true">{hintText}</span>
        {/if}
        <span>{label}</span>
      </span>
      <span class="vkb-cube-face vkb-cube-top" aria-hidden="true">
        {#if topSmile}
          {@render smileSvg('2.1')}
        {:else}
          <span>{topLabel ?? ''}</span>
        {/if}
      </span>
    </span>
    {#if key.popped}
      <span class={`vkb-pop vkb-pop-stack${popAlign === 'left' ? ' vkb-pop-left' : popAlign === 'right' ? ' vkb-pop-right' : ''}`} transition:popFold aria-hidden="true">
        <span class="vkb-alt vkb-alt-text" class:sel={!key.menuOpen}>{label}</span>
        {#each alts ?? [] as item, i (item.label)}
          <span class={hintLang ? 'vkb-alt' : 'vkb-alt vkb-alt-text'} class:sel={key.menuOpen && key.menuIndex === i}>
            {#if item.smile}
              {@render smileSvg('2.1')}
            {:else}
              {item.label}
            {/if}
          </span>
        {/each}
      </span>
    {/if}
  {:else}
    {#if icon === 'copy'}
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="11" height="11" rx="2" /><path d="M5 15V6a2 2 0 0 1 2-2h9" /></svg>
    {:else if icon === 'paste'}
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="8" y="2" width="8" height="4" rx="1" /><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" /></svg>
    {:else}
      <span>{label}</span>
    {/if}
    {#if key.popped}
      <span class={`vkb-pop vkb-pop-stack${popAlign === 'left' ? ' vkb-pop-left' : popAlign === 'right' ? ' vkb-pop-right' : ''}`} aria-hidden="true">
        <span class="vkb-alt vkb-alt-text sel">{label}</span>
      </span>
    {/if}
  {/if}
</button>
