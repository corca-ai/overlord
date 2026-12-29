<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import { keepSettled, type PageRow } from './page-row.svelte.ts';
  import type { Typist } from './typist.svelte.ts';
  import { middleDragAxis } from './vkb-gesture';
  import { EMOJI_PAGES, MATH_PAGES } from './vkb-symbols';
  import VkbKey from './VkbKey.svelte';

  interface Props {
    typist: Typist;
    disabled: boolean;
    ready: boolean;
    emoji: PageRow;
    math: PageRow;
    shiftKey: Snippet;
    bsKey: Snippet;
  }

  interface EmojiContact {
    id: number;
    startX: number;
    startY: number;
    startPage: number;
    axis: 'pending' | 'horizontal' | 'down';
    emoji: string | null;
  }

  let { typist, disabled, ready, emoji, math, shiftKey, bsKey }: Props = $props();
  untrack(() => {
    typist.chars.pagers.math = math;
    emoji.stops = () => EMOJI_PAGES.map((_, i) => i * (emojiBox?.clientWidth ?? 0));
    math.stops = () => MATH_PAGES.map((_, i) => i * (mathBox?.clientWidth ?? 0));
  });

  let emojiBox = $state<HTMLDivElement>();
  let mathBox = $state<HTMLDivElement>();
  let emojiActive = $state('');
  let emojiContact: EmojiContact | null = null;
  $effect(() => { if (disabled) { emojiContact = null; emojiActive = ''; emoji.cancel(); } });
  $effect(() => keepSettled(emoji, () => emojiBox));
  $effect(() => keepSettled(math, () => mathBox));

  function emojiDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    const btn = (e.target as HTMLElement | null)?.closest<HTMLElement>('[data-emoji]');
    const under = btn?.dataset['emoji'] ?? null;
    try { emojiBox?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    emojiContact = {
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startPage: emoji.page,
      axis: 'pending',
      emoji: under,
    };
    emojiActive = under ?? '';
  }

  function emojiMove(e: PointerEvent): void {
    const c = emojiContact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    const dx = e.clientX - c.startX;
    const dy = e.clientY - c.startY;
    if (c.axis === 'pending') {
      const next = middleDragAxis(dx, dy);
      if (next === 'down') { c.axis = 'down'; emojiActive = ''; typist.dismiss(); return; }
      if (next === 'horizontal') { c.axis = 'horizontal'; emoji.begin(); emojiActive = ''; }
    }
    if (c.axis === 'horizontal') {
      emoji.drag(c.startPage, dx);
    }
  }

  function emojiUp(e: PointerEvent): void {
    const c = emojiContact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    emojiContact = null;
    emojiActive = '';
    if (c.axis === 'horizontal') {
      emoji.end(c.startPage, e.clientX - c.startX);
    } else if (c.axis === 'pending' && c.emoji && !disabled) {
      typist.plain(c.emoji);
    }
  }

  function emojiCancel(e: PointerEvent): void {
    if (emojiContact?.id !== e.pointerId) return;
    const wasHoriz = emojiContact.axis === 'horizontal';
    emojiContact = null;
    emojiActive = '';
    if (wasHoriz) emoji.cancel();
  }
</script>

{#if typist.mode === 'emoji'}
  <div
    class="vkb-emoji-box"
    role="group"
    aria-label="Emoji picker · swipe left or right for pages"
    bind:this={emojiBox}
    onpointerdown={emojiDown}
    onpointermove={emojiMove}
    onpointerup={emojiUp}
    onpointercancel={emojiCancel}
    onlostpointercapture={emojiCancel}
  >
    <div
      class="vkb-emoji-track"
      class:dragging={emoji.dragging || !ready}
      style:width={`${EMOJI_PAGES.length * 100}%`}
      style:transform={`translateX(${-emoji.x}px)`}
    >
      {#each EMOJI_PAGES as page (page.id)}
        <div class="vkb-emoji-page" style:flex={`0 0 ${100 / EMOJI_PAGES.length}%`} style:width={`${100 / EMOJI_PAGES.length}%`}>
          {#each page.emojis as em (em)}
            <button type="button" class="vkb-key vkb-emoji-key" class:active={emojiActive === em} data-emoji={em} aria-label={em} {disabled}>
              <span>{em}</span>
            </button>
          {/each}
        </div>
      {/each}
    </div>
  </div>
{/if}

{#if typist.mode === 'math'}
  <div class="vkb-math-box" role="group" aria-label="Math symbols · swipe left or right for pages" bind:this={mathBox}>
    <div
      class="vkb-math-track"
      class:dragging={math.dragging || !ready}
      style:width={`${MATH_PAGES.length * 100}%`}
      style:transform={`translateX(${-math.x}px)`}
    >
      {#each MATH_PAGES as pageRows, pi (pi)}
        <div class="vkb-math-page" style:flex={`0 0 ${100 / MATH_PAGES.length}%`} style:width={`${100 / MATH_PAGES.length}%`}>
          <div class="vkb-row vkb-stagger-1">
            {#each pageRows[0] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-0-${i}`} keySpec={key} scrollTarget="math" isMath={true} chars={typist.chars} {disabled} />
            {/each}
          </div>
          <div class="vkb-row vkb-stagger-2">
            {#each pageRows[1] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-1-${i}`} keySpec={key} scrollTarget="math" isMath={true} chars={typist.chars} {disabled} />
            {/each}
          </div>
          <div class="vkb-row vkb-stagger-3">
            {@render shiftKey()}
            {#each pageRows[2] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-2-${i}`} keySpec={key} scrollTarget="math" isMath={true} extraClass="vkb-row3-key" chars={typist.chars} {disabled} />
            {/each}
            {@render bsKey()}
          </div>
        </div>
      {/each}
    </div>
  </div>
{/if}
