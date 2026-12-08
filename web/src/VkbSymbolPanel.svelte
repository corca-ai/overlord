<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import { boundedDragOffset, middleDragAxis, stepSnapIndex } from './vkb-gesture';
  import { EMOJI_PAGES, MATH_PAGES } from './vkb-symbols';
  import VkbKey, { type CharHandlers, type CharVisualState } from './VkbKey.svelte';

  interface Props {
    mode: 'text' | 'emoji' | 'math';
    disabled: boolean;
    ready: boolean;
    shiftActive: boolean;
    emojiPage?: number;
    mathPage?: number;
    charState: CharVisualState;
    charHandlers: CharHandlers;
    onemoji: (emoji: string) => void;
    ondismiss: () => void;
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

  let {
    mode,
    disabled,
    ready,
    shiftActive,
    emojiPage = $bindable(0),
    mathPage = $bindable(0),
    charState,
    charHandlers,
    onemoji,
    ondismiss,
    shiftKey,
    bsKey,
  }: Props = $props();

  let emojiBox = $state<HTMLDivElement>();
  let emojiScrollX = $state(0);
  let emojiDragging = $state(false);
  let emojiActive = $state('');
  let emojiContact: EmojiContact | null = null;

  let mathBox = $state<HTMLDivElement>();
  let mathScrollX = $state(0);
  let mathDragging = $state(false);

  function emojiSnapPoints(): readonly number[] {
    const w = emojiBox?.clientWidth ?? 0;
    return EMOJI_PAGES.map((_, i) => i * w);
  }

  export function syncEmojiSnap(): void {
    emojiScrollX = emojiSnapPoints()[emojiPage] ?? 0;
  }

  export function jumpEmojiPage(index: number): void {
    if (disabled) return;
    emojiPage = Math.max(0, Math.min(EMOJI_PAGES.length - 1, index));
    emojiDragging = false;
    syncEmojiSnap();
  }

  function mathSnapPoints(): readonly number[] {
    const w = mathBox?.clientWidth ?? 0;
    return MATH_PAGES.map((_, i) => i * w);
  }

  export function syncMathSnap(): void {
    mathScrollX = mathSnapPoints()[mathPage] ?? 0;
  }

  export function getMathPage(): number {
    return mathPage;
  }

  export function beginMathDrag(): void {
    mathDragging = true;
  }

  export function dragMath(startPage: number, dx: number): void {
    mathScrollX = boundedDragOffset(startPage, dx, mathSnapPoints());
  }

  export function endMathDrag(startPage: number, dx: number): void {
    mathDragging = false;
    mathPage = stepSnapIndex(startPage, dx, MATH_PAGES.length);
    syncMathSnap();
  }

  export function cancelMathDrag(): void {
    mathDragging = false;
    syncMathSnap();
  }

  export function reset(): void {
    mathDragging = false;
    emojiContact = null;
    emojiDragging = false;
    emojiActive = '';
  }

  $effect(() => {
    const box = emojiBox;
    if (!box) return;
    untrack(syncEmojiSnap);
    const observer = new ResizeObserver(() => {
      if (!emojiDragging) syncEmojiSnap();
    });
    observer.observe(box);
    return () => { observer.disconnect(); };
  });

  $effect(() => {
    const box = mathBox;
    if (!box) return;
    untrack(syncMathSnap);
    const observer = new ResizeObserver(() => {
      if (!mathDragging) syncMathSnap();
    });
    observer.observe(box);
    return () => { observer.disconnect(); };
  });

  function emojiDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    const btn = (e.target as HTMLElement | null)?.closest<HTMLElement>('[data-emoji]');
    const emoji = btn?.dataset['emoji'] ?? null;
    try { emojiBox?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    emojiContact = {
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startPage: emojiPage,
      axis: 'pending',
      emoji,
    };
    emojiActive = emoji ?? '';
  }

  function emojiMove(e: PointerEvent): void {
    const c = emojiContact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    const dx = e.clientX - c.startX;
    const dy = e.clientY - c.startY;
    if (c.axis === 'pending') {
      const next = middleDragAxis(dx, dy);
      if (next === 'down') { c.axis = 'down'; emojiActive = ''; ondismiss(); return; }
      if (next === 'horizontal') { c.axis = 'horizontal'; emojiDragging = true; emojiActive = ''; }
    }
    if (c.axis === 'horizontal') {
      emojiScrollX = boundedDragOffset(c.startPage, dx, emojiSnapPoints());
    }
  }

  function emojiUp(e: PointerEvent): void {
    const c = emojiContact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    emojiContact = null;
    emojiActive = '';
    if (c.axis === 'horizontal') {
      emojiDragging = false;
      emojiPage = stepSnapIndex(c.startPage, e.clientX - c.startX, EMOJI_PAGES.length);
      syncEmojiSnap();
    } else if (c.axis === 'pending' && c.emoji && !disabled) {
      onemoji(c.emoji);
    }
  }

  function emojiCancel(e: PointerEvent): void {
    if (emojiContact?.id !== e.pointerId) return;
    const wasHoriz = emojiContact.axis === 'horizontal';
    emojiContact = null;
    emojiActive = '';
    if (wasHoriz) { emojiDragging = false; syncEmojiSnap(); }
  }
</script>

{#if mode === 'emoji'}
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
      class:dragging={emojiDragging || !ready}
      style:width={`${EMOJI_PAGES.length * 100}%`}
      style:transform={`translateX(${-emojiScrollX}px)`}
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

{#if mode === 'math'}
  <div class="vkb-math-box" role="group" aria-label="Math symbols · swipe left or right for pages" bind:this={mathBox}>
    <div
      class="vkb-math-track"
      class:dragging={mathDragging || !ready}
      style:width={`${MATH_PAGES.length * 100}%`}
      style:transform={`translateX(${-mathScrollX}px)`}
    >
      {#each MATH_PAGES as pageRows, pi (pi)}
        <div class="vkb-math-page" style:flex={`0 0 ${100 / MATH_PAGES.length}%`} style:width={`${100 / MATH_PAGES.length}%`}>
          <div class="vkb-row vkb-stagger-1">
            {#each pageRows[0] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-0-${i}`} keySpec={key} scrollTarget="math" isMath={true} {shiftActive} {charState} {charHandlers} {disabled} />
            {/each}
          </div>
          <div class="vkb-row vkb-stagger-2">
            {#each pageRows[1] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-1-${i}`} keySpec={key} scrollTarget="math" isMath={true} {shiftActive} {charState} {charHandlers} {disabled} />
            {/each}
          </div>
          <div class="vkb-row vkb-stagger-3">
            {@render shiftKey()}
            {#each pageRows[2] ?? [] as key, i (key.label + i)}
              <VkbKey id={`m-${pi}-2-${i}`} keySpec={key} scrollTarget="math" isMath={true} extraClass="vkb-row3-key" {shiftActive} {charState} {charHandlers} {disabled} />
            {/each}
            {@render bsKey()}
          </div>
        </div>
      {/each}
    </div>
  </div>
{/if}
