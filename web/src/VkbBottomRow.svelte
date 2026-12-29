<script lang="ts">
  import type { Typist } from './typist.svelte.ts';
  import { EMOJI_PAGES, MATH_PAGES } from './vkb-symbols';
  import { SLASH_KEY } from './vkb-char';
  import { grab } from './vkb-touch';
  import VkbArcMenu from './VkbArcMenu.svelte';
  import VkbBackspace from './VkbBackspace.svelte';
  import VkbKey from './VkbKey.svelte';
  import VkbModButton from './VkbModButton.svelte';

  interface Props {
    typist: Typist;
    disabled: boolean;
    emojiPage: number;
    mathPage: number;
    onemojitab: (index: number) => void;
  }
  let { typist, disabled, emojiPage, mathPage, onemojitab }: Props = $props();
  const { space, enter, backspace } = $derived(typist);
  const mode = $derived(typist.mode);
  /** The language it leads to, or back to from the symbols. */
  const other = $derived((typist.language === 'ko') === (mode === 'text') ? 'EN' : '한');
</script>

<div class="vkb-row vkb-bottom">
  <VkbModButton
    key={typist.languageKey}
    label={other}
    ariaLabel="Switch language · hold or swipe up for Emoji / Math"
    extraClass="vkb-lang"
    on={mode !== 'text'}
    hintLang={true}
    topSmile={true}
    popAlign="left"
    {disabled}
  />
  {#if mode === 'emoji'}
    <div class="vkb-emoji-tabs" role="tablist" aria-label="Emoji pages">
      {#each EMOJI_PAGES as page, pi (page.id)}
        <button
          type="button"
          class="vkb-key vkb-mod vkb-emoji-tab"
          class:on={emojiPage === pi}
          role="tab"
          aria-selected={emojiPage === pi}
          aria-label={page.label}
          {disabled}
          onpointerdown={(e) => { e.preventDefault(); e.stopPropagation(); onemojitab(pi); }}
        >
          <span>{page.icon}</span>
        </button>
      {/each}
    </div>
    <VkbBackspace extraClass="vkb-emoji-bs" {disabled} key={backspace} />
  {:else}
    <VkbModButton
      key={typist.ctrlKey}
      label="ctrl"
      ariaLabel="Control"
      extraClass="vkb-bottom-mod"
      on={typist.ctrlActive}
      ariaPressed={typist.ctrlActive}
      {disabled}
    />
    <VkbModButton
      key={typist.altKey}
      label="alt"
      ariaLabel="Alt / Option"
      extraClass="vkb-bottom-mod"
      on={typist.altActive}
      ariaPressed={typist.altActive}
      {disabled}
    />
    <button
      type="button"
      class="vkb-key vkb-space"
      class:active={space.active}
      aria-label="Space · swipe up for menu"
      {disabled}
      onpointerdown={(e) => { if (grab(e, disabled)) space.down(e); }}
      onpointermove={(e) => { if (space.move(e)) e.preventDefault(); }}
      onpointerup={(e) => { if (space.up(e)) e.preventDefault(); }}
      onpointercancel={(e) => { space.cancel(e); }}
      onlostpointercapture={(e) => { space.cancel(e); }}
    >
      <span>space</span>
      {#if mode === 'math'}
        <span class="vkb-page-dots" aria-hidden="true">
          {#each MATH_PAGES as _, pi (pi)}<span class="vkb-dot" class:on={mathPage === pi}></span>{/each}
        </span>
      {/if}
    </button>
    <VkbKey
      id="b-slash"
      keySpec={SLASH_KEY}
      scrollTarget={null}
      extraClass="vkb-bottom-mod"
      ariaLabel="Slash · swipe up for Question Mark"
      chars={typist.chars}
      {disabled}
    />
    <button
      type="button"
      class="vkb-key vkb-return"
      class:active={enter.active}
      aria-label="Enter"
      {disabled}
      onpointerdown={(e) => { if (grab(e, disabled)) enter.down(e); }}
      onpointermove={(e) => { if (enter.move(e)) e.preventDefault(); }}
      onpointerup={(e) => { if (enter.up(e)) e.preventDefault(); }}
      onpointercancel={(e) => { enter.cancel(e); }}
      onlostpointercapture={(e) => { enter.cancel(e); }}
    >
      <span>↵</span>
      {#if enter.popped}
        <span class="vkb-pop vkb-pop-stack vkb-pop-right" aria-hidden="true">
          <span class="vkb-alt sel">↵</span>
        </span>
      {/if}
    </button>
  {/if}
</div>
{#if space.arc}
  <VkbArcMenu geo={space.arc} activeIndex={space.chosen} outOfTrack={space.out} />
{/if}
