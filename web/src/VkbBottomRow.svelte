<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { HeldKeys } from './held-keys';
  import { EMOJI_PAGES, MATH_PAGES } from './vkb-symbols';
  import {
    ARC_CANCEL_TAP_DIST,
    buildArcGeometry,
    detectSwipeUpHand,
    evaluateArcPointer,
    followArcPointer,
    type ArcMenuGeometry,
    type ArcMenuId,
  } from './vkb-arc-menu';
  import VkbArcMenu from './VkbArcMenu.svelte';
  import VkbBackspace from './VkbBackspace.svelte';
  import VkbKey, { POPUP_DELAY_MS, SLASH_KEY, type CharHandlers, type CharVisualState } from './VkbKey.svelte';
  import VkbModButton, { type ModAlt } from './VkbModButton.svelte';

  interface Props {
    mode: 'text' | 'emoji' | 'math';
    langKeyLabel: string;
    langAlts: readonly ModAlt[];
    emojiPage: number;
    mathPage: number;
    ctrlActive: boolean;
    ctrlChordUsed: boolean;
    altActive: boolean;
    altChordUsed: boolean;
    shiftActive: boolean;
    charState: CharVisualState;
    charHandlers: CharHandlers;
    disabled: boolean;
    held: HeldKeys;
    resetEpoch: number;
    onlang: () => void;
    onctrl: () => void;
    onctrlhold: (held: boolean) => void;
    onalt: () => void;
    onalthold: (held: boolean) => void;
    onspace: () => void;
    onmenu?: ((id: ArcMenuId) => void) | undefined;
    onarcchange?: ((open: boolean) => void) | undefined;
    onenter: () => void;
    onbackspace: () => unknown;
    onemojitab: (index: number) => void;
    ondismiss: () => void;
    onpopchange: (open: boolean) => void;
  }

  interface SpaceContact {
    pointerId: number;
    startX: number;
    startY: number;
    mode: 'tap' | 'arc' | 'cancelled';
  }

  interface EnterContact {
    pointerId: number;
    startX: number;
    startY: number;
    holdTimer: ReturnType<typeof setTimeout> | undefined;
    cancelled: boolean;
  }

  let {
    mode,
    langKeyLabel,
    langAlts,
    emojiPage,
    mathPage,
    ctrlActive,
    ctrlChordUsed,
    altActive,
    altChordUsed,
    shiftActive,
    charState,
    charHandlers,
    disabled,
    held,
    resetEpoch,
    onlang,
    onctrl,
    onctrlhold,
    onalt,
    onalthold,
    onspace,
    onmenu,
    onarcchange,
    onenter,
    onbackspace,
    onemojitab,
    ondismiss,
    onpopchange,
  }: Props = $props();

  let spaceActive = $state(false);
  let spaceContact: SpaceContact | null = null;
  let arcGeo = $state.raw<ArcMenuGeometry | null>(null);
  let arcActive = $state(-1);
  let arcOut = $state(false);
  let enterActive = $state(false);
  let enterPop = $state(false);
  let enterContact: EnterContact | null = null;
  let enterPopReported = false;

  function setEnterPop(open: boolean): void {
    enterPop = open;
    if (enterPopReported !== open) {
      enterPopReported = open;
      onpopchange(open);
    }
  }

  function clearEnter(): void {
    held.drop(releaseEnter);
    clearTimeout(enterContact?.holdTimer);
    enterContact = null;
    enterActive = false;
    setEnterPop(false);
  }

  function clearSpace(): void {
    const wasOpen = arcGeo !== null;
    held.drop(releaseSpace);
    spaceContact = null;
    spaceActive = false;
    arcGeo = null;
    arcActive = -1;
    arcOut = false;
    if (wasOpen) onarcchange?.(false);
  }

  export function reset(): void {
    clearSpace();
    clearEnter();
  }

  function updateArc(x: number, y: number): void {
    if (!arcGeo) return;
    const nextGeo = followArcPointer(arcGeo, x, y, window.innerWidth);
    arcGeo = nextGeo;
    const result = evaluateArcPointer(nextGeo, x, y);
    arcActive = result.activeIndex;
    arcOut = result.outOfTrack;
  }

  function spaceDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    // The other thumb may still be on this very key.
    held.settle();
    clearSpace();
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    held.press(releaseSpace);
    spaceContact = { pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, mode: 'tap' };
    spaceActive = true;
  }

  function spaceMove(e: PointerEvent): void {
    const c = spaceContact;
    if (!c || c.pointerId !== e.pointerId || c.mode === 'cancelled') return;
    e.preventDefault();
    if (c.mode === 'arc') {
      updateArc(e.clientX, e.clientY);
      return;
    }
    const dx = e.clientX - c.startX;
    const dy = e.clientY - c.startY;
    const detected = detectSwipeUpHand(dx, dy, c.startX, window.innerWidth);
    if (detected) {
      c.mode = 'arc';
      arcGeo = buildArcGeometry({ x: c.startX, y: c.startY }, detected.theta, detected.hand, window.innerWidth);
      onarcchange?.(true);
      updateArc(e.clientX, e.clientY);
      return;
    }
    if (Math.hypot(dx, dy) >= ARC_CANCEL_TAP_DIST) {
      c.mode = 'cancelled';
      spaceActive = false;
    }
  }

  /** With its menu open, Space waits for the finger that chooses from it. */
  function releaseSpace(): void {
    if (spaceContact?.mode !== 'tap') return;
    clearSpace();
    if (!disabled) onspace();
  }

  function spaceUp(e: PointerEvent): void {
    const c = spaceContact;
    if (!c || c.pointerId !== e.pointerId) return;
    e.preventDefault();
    if (c.mode === 'tap') { releaseSpace(); return; }
    const chosen = c.mode === 'arc' && !arcOut && arcActive >= 0 ? (arcGeo?.items[arcActive]?.item.id ?? null) : null;
    clearSpace();
    if (!disabled && chosen) onmenu?.(chosen);
  }

  function spaceCancel(e: PointerEvent): void {
    if (spaceContact?.pointerId === e.pointerId) clearSpace();
  }

  function enterDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    held.settle();
    clearEnter();
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    const contact: EnterContact = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      holdTimer: undefined,
      cancelled: false,
    };
    contact.holdTimer = setTimeout(() => {
      if (enterContact !== contact || contact.cancelled) return;
      setEnterPop(true);
    }, POPUP_DELAY_MS);
    held.press(releaseEnter);
    enterContact = contact;
    enterActive = true;
  }

  function enterMove(e: PointerEvent): void {
    const c = enterContact;
    if (!c || c.pointerId !== e.pointerId || c.cancelled) return;
    e.preventDefault();
    if (Math.hypot(e.clientX - c.startX, e.clientY - c.startY) >= 28) {
      c.cancelled = true;
      clearTimeout(c.holdTimer);
      enterActive = false;
      setEnterPop(false);
    }
  }

  function releaseEnter(): void {
    const c = enterContact;
    clearEnter();
    if (c && !disabled && !c.cancelled) onenter();
  }

  function enterUp(e: PointerEvent): void {
    if (enterContact?.pointerId !== e.pointerId) return;
    e.preventDefault();
    releaseEnter();
  }

  function enterCancel(e: PointerEvent): void {
    if (enterContact?.pointerId === e.pointerId) clearEnter();
  }

  $effect(() => {
    if (disabled) reset();
  });

  onDestroy(reset);
</script>

<div class="vkb-row vkb-bottom">
  <VkbModButton
    label={langKeyLabel}
    ariaLabel="Switch language · hold or swipe up for Emoji / Math"
    extraClass="vkb-lang"
    on={mode !== 'text'}
    alts={langAlts}
    hintLang={true}
    topSmile={true}
    popAlign="left"
    {disabled}
    {resetEpoch}
    onaction={onlang}
    {ondismiss}
    {onpopchange}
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
    <VkbBackspace extraClass="vkb-emoji-bs" {disabled} {held} {resetEpoch} {onbackspace} {onpopchange} />
  {:else}
    <VkbModButton
      label="ctrl"
      ariaLabel="Control"
      extraClass="vkb-bottom-mod"
      on={ctrlActive}
      ariaPressed={ctrlActive}
      chordUsed={ctrlChordUsed}
      {disabled}
      {resetEpoch}
      onaction={onctrl}
      onholdchange={onctrlhold}
      {ondismiss}
      {onpopchange}
    />
    <VkbModButton
      label="alt"
      ariaLabel="Alt / Option"
      extraClass="vkb-bottom-mod"
      on={altActive}
      ariaPressed={altActive}
      chordUsed={altChordUsed}
      {disabled}
      {resetEpoch}
      onaction={onalt}
      onholdchange={onalthold}
      {ondismiss}
      {onpopchange}
    />
    <button
      type="button"
      class="vkb-key vkb-space"
      class:active={spaceActive}
      aria-label="Space · swipe up for menu"
      {disabled}
      onpointerdown={spaceDown}
      onpointermove={spaceMove}
      onpointerup={spaceUp}
      onpointercancel={spaceCancel}
      onlostpointercapture={spaceCancel}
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
      {shiftActive}
      {charState}
      {charHandlers}
      {disabled}
    />
    <button
      type="button"
      class="vkb-key vkb-return"
      class:active={enterActive}
      aria-label="Enter"
      {disabled}
      onpointerdown={enterDown}
      onpointermove={enterMove}
      onpointerup={enterUp}
      onpointercancel={enterCancel}
      onlostpointercapture={enterCancel}
    >
      <span>↵</span>
      {#if enterPop}
        <span class="vkb-pop vkb-pop-stack vkb-pop-right" aria-hidden="true">
          <span class="vkb-alt sel">↵</span>
        </span>
      {/if}
    </button>
  {/if}
</div>
{#if arcGeo}
  <VkbArcMenu geo={arcGeo} activeIndex={arcActive} outOfTrack={arcOut} />
{/if}
