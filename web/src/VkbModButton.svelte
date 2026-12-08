<script module lang="ts">
  export interface ModAlt {
    label: string;
    smile?: boolean;
    run: () => void;
  }
</script>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import { middleDragAxis, swipeDownFirst, swipeUpCancelled, swipeUpShift } from './vkb-gesture';
  import { evalVerticalStack, flipVerticalAxis, POPUP_DELAY_MS, popFold } from './VkbKey.svelte';

  interface Props {
    label: string;
    ariaLabel: string;
    extraClass?: string;
    on?: boolean;
    ariaPressed?: boolean;
    disabled: boolean;
    scrollable?: boolean;
    alts?: readonly ModAlt[];
    hintText?: string;
    hintLang?: boolean;
    topLabel?: string;
    topSmile?: boolean;
    icon?: 'copy' | 'paste' | undefined;
    popAlign?: 'center' | 'left' | 'right';
    chordUsed?: boolean;
    resetEpoch?: number;
    onaction: () => void;
    ondismiss: () => void;
    onholdchange?: (held: boolean) => void;
    onpopchange?: (open: boolean) => void;
    onhscrollstart?: () => number;
    onhscrollmove?: (startSnap: number, dx: number) => void;
    onhscrollend?: (startSnap: number, dx: number) => void;
    onhscrollcancel?: () => void;
  }

  interface ModContact {
    pointerId: number;
    startX: number;
    startY: number;
    keyHeight: number;
    startSnap: number;
    axis: 'pending' | 'horizontal' | 'up' | 'down' | 'dismiss';
    held: boolean;
    holdTimer: ReturnType<typeof setTimeout> | undefined;
    swipedUp: boolean;
    altIndex: number;
    cancelled: boolean;
  }

  let {
    label,
    ariaLabel,
    extraClass = '',
    on = false,
    ariaPressed,
    disabled,
    scrollable = false,
    alts,
    hintText,
    hintLang = false,
    topLabel,
    topSmile = false,
    icon,
    popAlign = 'center',
    chordUsed = false,
    resetEpoch = 0,
    onaction,
    ondismiss,
    onholdchange,
    onpopchange,
    onhscrollstart,
    onhscrollmove,
    onhscrollend,
    onhscrollcancel,
  }: Props = $props();

  let active = $state(false);
  let popVisible = $state(false);
  let menuOpen = $state(false);
  let menuIndex = $state(0);
  let swipedDown = $state(false);

  let contact: ModContact | null = null;
  let popReported = false;
  let holding = false;

  const isCube = $derived(Boolean(alts));
  const showPop = $derived(!chordUsed && (popVisible || menuOpen));

  function syncPopReport(open: boolean): void {
    if (popReported !== open) {
      popReported = open;
      onpopchange?.(open);
    }
  }

  function releaseHold(): void {
    if (!holding) return;
    holding = false;
    onholdchange?.(false);
  }

  function clearVisual(): void {
    active = false;
    popVisible = false;
    menuOpen = false;
    swipedDown = false;
    syncPopReport(false);
  }

  export function reset(): void {
    clearTimeout(contact?.holdTimer);
    contact = null;
    clearVisual();
    releaseHold();
  }

  function lockVerticalStack(c: ModContact, axis: 'up' | 'down'): void {
    c.axis = axis;
    releaseHold();
  }

  function moveHeld(c: ModContact, clientY: number, dx: number, dy: number): boolean {
    const kh = c.keyHeight;
    if (swipeUpCancelled(dx, dy, kh)) {
      c.cancelled = true;
      clearTimeout(c.holdTimer);
      clearVisual();
      releaseHold();
      return true;
    }
    if (swipeUpShift(c.startY, clientY, false, kh) && alts) {
      lockVerticalStack(c, 'up');
    } else if (swipeDownFirst(c.startY, clientY, false, kh) && alts) {
      lockVerticalStack(c, 'down');
    } else if (middleDragAxis(dx, dy, kh) === 'down') {
      c.axis = 'dismiss';
      ondismiss();
      return true;
    }
    return false;
  }

  function resolveAxis(c: ModContact, clientY: number, dx: number, dy: number): boolean {
    const nextAxis = middleDragAxis(dx, dy, c.keyHeight);
    if (!c.held && !c.swipedUp && scrollable && nextAxis === 'horizontal') {
      clearTimeout(c.holdTimer);
      c.axis = 'horizontal';
      clearVisual();
      releaseHold();
      c.startSnap = onhscrollstart?.() ?? c.startSnap;
      return false;
    }
    if (nextAxis === 'up' && alts) {
      lockVerticalStack(c, 'up');
    } else if (alts && swipeDownFirst(c.startY, clientY, false, c.keyHeight) && Math.abs(dy) >= Math.abs(dx)) {
      lockVerticalStack(c, 'down');
    } else if (nextAxis === 'down') {
      c.axis = 'dismiss';
      ondismiss();
      return true;
    }
    return false;
  }

  function applyAltVisual(c: ModContact, next: boolean, nextAlt: number, nextCancelled: boolean): void {
    const down = c.axis === 'down';
    if (nextCancelled) {
      clearVisual();
      return;
    }
    active = true;
    if (down) popVisible = false;
    else if (c.held) popVisible = true;
    menuOpen = !down && next;
    menuIndex = nextAlt;
    swipedDown = down && next;
    syncPopReport(popVisible || menuOpen);
  }

  function updateAlts(c: ModContact, clientY: number, dx: number, dy: number): void {
    if (!alts) return;
    const kh = c.keyHeight;
    const prevAxis = c.axis;
    if (c.axis === 'up' || c.axis === 'down') {
      c.axis = flipVerticalAxis(c.axis, c.startY, clientY, kh);
    }
    const { next, nextAlt } = evalVerticalStack({
      axis: c.axis,
      startY: c.startY,
      clientY,
      wasSwiped: c.swipedUp,
      altCount: alts.length,
      kh,
    });
    const nextCancelled = (next || c.held) && swipeUpCancelled(dx, dy, kh, c.axis === 'up' ? alts.length : 0);
    if (c.axis === prevAxis && next === c.swipedUp && nextAlt === c.altIndex && nextCancelled === c.cancelled) return;
    c.swipedUp = next;
    c.altIndex = nextAlt;
    c.cancelled = nextCancelled;
    applyAltVisual(c, next, nextAlt, nextCancelled);
  }

  function onpointerdown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    reset();
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    holding = true;
    onholdchange?.(true);
    const c: ModContact = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      keyHeight: target?.getBoundingClientRect().height || 41,
      startSnap: 0,
      axis: 'pending',
      held: false,
      holdTimer: undefined,
      swipedUp: false,
      altIndex: 0,
      cancelled: false,
    };
    c.holdTimer = setTimeout(() => {
      if (contact !== c || c.cancelled || c.axis === 'horizontal' || c.axis === 'down' || c.axis === 'dismiss') return;
      if (chordUsed) return;
      c.held = true;
      popVisible = true;
      syncPopReport(true);
    }, POPUP_DELAY_MS);
    contact = c;
    active = true;
  }

  function onpointermove(e: PointerEvent): void {
    const c = contact;
    if (!c || c.pointerId !== e.pointerId) return;
    e.preventDefault();
    if (chordUsed) return;
    const dx = e.clientX - c.startX;
    const dy = e.clientY - c.startY;
    if (c.held && c.axis === 'pending' && moveHeld(c, e.clientY, dx, dy)) return;
    if (c.axis === 'pending' && resolveAxis(c, e.clientY, dx, dy)) return;
    if (c.axis === 'horizontal') {
      onhscrollmove?.(c.startSnap, dx);
      return;
    }
    updateAlts(c, e.clientY, dx, dy);
  }

  function onpointerup(e: PointerEvent): void {
    const c = contact;
    if (!c || c.pointerId !== e.pointerId) return;
    e.preventDefault();
    clearTimeout(c.holdTimer);
    contact = null;
    clearVisual();
    const wasChordUsed = chordUsed;
    releaseHold();
    if (c.axis === 'horizontal') {
      onhscrollend?.(c.startSnap, e.clientX - c.startX);
    } else if (!disabled && c.axis !== 'dismiss' && !c.cancelled && !wasChordUsed) {
      if (c.swipedUp && alts) alts[c.altIndex]?.run();
      else onaction();
    }
  }

  function onpointercancel(e: PointerEvent): void {
    const c = contact;
    if (!c || c.pointerId !== e.pointerId) return;
    clearTimeout(c.holdTimer);
    contact = null;
    clearVisual();
    releaseHold();
    if (c.axis === 'horizontal') onhscrollcancel?.();
  }

  $effect(() => {
    if (chordUsed) {
      popVisible = false;
      syncPopReport(false);
    }
  });

  $effect(() => {
    if (disabled) reset();
  });

  $effect(() => {
    if (resetEpoch > 0) reset();
  });

  onDestroy(reset);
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
  class:active
  aria-label={ariaLabel}
  aria-pressed={ariaPressed}
  {disabled}
  {onpointerdown}
  {onpointermove}
  {onpointerup}
  {onpointercancel}
  onlostpointercapture={onpointercancel}
>
  {#if isCube}
    <span class="vkb-cube" class:rolled={swipedDown}>
      <span class="vkb-cube-face vkb-cube-front">
        {#if !menuOpen && hintLang}
          <span class="vkb-hint vkb-hint-lang" aria-hidden="true">
            {@render smileSvg('2.2')}
            <span class="vkb-hint-sigma">Σ</span>
          </span>
        {:else if !menuOpen && hintText}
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
    {#if showPop}
      <span class={`vkb-pop vkb-pop-stack${popAlign === 'left' ? ' vkb-pop-left' : popAlign === 'right' ? ' vkb-pop-right' : ''}`} transition:popFold aria-hidden="true">
        <span class="vkb-alt vkb-alt-text" class:sel={!menuOpen}>{label}</span>
        {#each alts ?? [] as item, i (item.label)}
          <span class={hintLang ? 'vkb-alt' : 'vkb-alt vkb-alt-text'} class:sel={menuOpen && menuIndex === i}>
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
    {#if showPop}
      <span class={`vkb-pop vkb-pop-stack${popAlign === 'left' ? ' vkb-pop-left' : popAlign === 'right' ? ' vkb-pop-right' : ''}`} aria-hidden="true">
        <span class="vkb-alt vkb-alt-text sel">{label}</span>
      </span>
    {/if}
  {/if}
</button>
