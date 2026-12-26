<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { HeldKeys } from './held-keys';
  import { repeater } from './key-repeat';
  import { POPUP_DELAY_MS } from './VkbKey.svelte';

  interface Props {
    disabled: boolean;
    held: HeldKeys;
    extraClass?: string;
    resetEpoch?: number;
    onbackspace: () => unknown;
    onpopchange?: (open: boolean) => void;
  }

  interface BsContact {
    id: number;
    startX: number;
    startY: number;
    held: boolean;
    holdTimer: ReturnType<typeof setTimeout> | undefined;
    cancelled: boolean;
    repeated: boolean;
  }

  let { disabled, held, extraClass = 'vkb-bs', resetEpoch = 0, onbackspace, onpopchange }: Props = $props();
  const repeat = repeater();

  let bsActive = $state(false);
  let bsPop = $state(false);
  let bsCancelled = $state(false);

  let bsContact: BsContact | null = null;
  let repeatDelay: ReturnType<typeof setTimeout> | undefined;
  let repeatTick: ReturnType<typeof setInterval> | undefined;
  let popReported = false;

  function setPop(open: boolean): void {
    bsPop = open;
    if (popReported !== open) {
      popReported = open;
      onpopchange?.(open);
    }
  }

  function stopRepeat(): void {
    clearTimeout(repeatDelay);
    clearInterval(repeatTick);
    repeatDelay = undefined;
    repeatTick = undefined;
  }

  export function clear(): void {
    held.drop(release);
    stopRepeat();
    clearTimeout(bsContact?.holdTimer);
    bsContact = null;
    bsActive = false;
    setPop(false);
    bsCancelled = false;
  }

  function bsDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    // The other thumb may still be on this very key.
    held.settle();
    clear();
    const contact: BsContact = {
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      held: false,
      holdTimer: undefined,
      cancelled: false,
      repeated: false,
    };
    contact.holdTimer = setTimeout(() => {
      if (bsContact !== contact || contact.cancelled) return;
      contact.held = true;
      setPop(true);
    }, POPUP_DELAY_MS);
    held.press(release);
    bsContact = contact;
    bsActive = true;
    repeatDelay = setTimeout(() => {
      if (!bsContact || bsContact.cancelled || disabled) return;
      bsContact.repeated = true;
      repeat(onbackspace);
      repeatTick = setInterval(() => {
        if (!bsContact || bsContact.cancelled || disabled) { stopRepeat(); return; }
        repeat(onbackspace);
      }, 55);
    }, 320);
  }

  function bsMove(e: PointerEvent): void {
    const c = bsContact;
    if (!c || c.id !== e.pointerId || c.repeated || c.cancelled) return;
    e.preventDefault();
    if (Math.hypot(e.clientX - c.startX, e.clientY - c.startY) >= 28) {
      stopRepeat();
      clearTimeout(c.holdTimer);
      c.cancelled = true;
      bsCancelled = true;
      setPop(false);
    }
  }

  function release(): void {
    const c = bsContact;
    clear();
    if (c && !disabled && !c.cancelled && !c.repeated) onbackspace();
  }

  function bsUp(e: PointerEvent): void {
    if (bsContact?.id !== e.pointerId) return;
    e.preventDefault();
    release();
  }

  function bsCancel(e: PointerEvent): void {
    if (bsContact?.id === e.pointerId) clear();
  }

  $effect(() => {
    if (disabled) clear();
  });

  $effect(() => {
    if (resetEpoch > 0) clear();
  });

  onDestroy(clear);
</script>

<button
  type="button"
  class={`vkb-key vkb-mod ${extraClass}`}
  class:active={bsActive}
  aria-label="Backspace"
  {disabled}
  onpointerdown={bsDown}
  onpointermove={bsMove}
  onpointerup={bsUp}
  onpointercancel={bsCancel}
  onlostpointercapture={bsCancel}
>
  <span>⌫</span>
  {#if bsPop && !bsCancelled}
    <span class="vkb-pop vkb-pop-stack vkb-pop-right" aria-hidden="true">
      <span class="vkb-alt vkb-alt-text sel">⌫</span>
    </span>
  {/if}
</button>
