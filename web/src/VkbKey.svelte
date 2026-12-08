<script module lang="ts">
  import type { TransitionConfig } from 'svelte/transition';
  import type { Direction } from './direction-pad';
  import { pickVerticalAltIndex, swipeDownFirst, swipeUpShift } from './vkb-gesture';
  import type { KeySpec } from './vkb-symbols';

  export const POPUP_DELAY_MS = 200;

  export type ScrollTarget = 'num' | 'math' | null;

  export interface ActiveChar {
    id: string;
    key: KeySpec;
    scrollTarget: ScrollTarget;
    nubZone: boolean;
    startX: number;
    startY: number;
    keyHeight: number;
    startSnap: number;
    axis: 'pending' | 'horizontal' | 'up' | 'down' | 'dismiss' | 'nub';
    held: boolean;
    holdTimer: ReturnType<typeof setTimeout> | undefined;
    swipedUp: boolean;
    altIndex: number;
    cancelled: boolean;
    committed: boolean;
    chordShift: boolean;
    chordCtrl: boolean;
    chordAlt: boolean;
    nubDir: Direction | null;
  }

  export function isPendingChar(entry: ActiveChar): boolean {
    return !entry.committed && !entry.cancelled && entry.axis !== 'horizontal' && entry.axis !== 'dismiss' && entry.axis !== 'nub';
  }

  export function showCharPopup(entry: ActiveChar | null, isDown: boolean): boolean {
    return Boolean(entry && !isDown && ((entry.held && !entry.nubZone) || entry.swipedUp));
  }

  export function shouldUseCharNub(entry: ActiveChar): boolean {
    return entry.axis === 'nub' || (entry.nubZone && entry.held && entry.axis === 'pending');
  }

  export interface CharVisualState {
    id: string;
    popId: string;
    shiftedId: string;
    downId: string;
    altIndex: number;
  }

  export interface CharHandlers {
    down: (id: string, key: KeySpec, scrollTarget: ScrollTarget) => (e: PointerEvent) => void;
    move: (e: PointerEvent) => void;
    up: (e: PointerEvent) => void;
    cancel: (e: PointerEvent) => void;
  }

  export const NUM_ROW: readonly KeySpec[] = [
    { label: '1', shift: '!', alts: ['!', '`', '~'], hintText: '!`~' },
    { label: '2', shift: '@', hint: true },
    { label: '3', shift: '#', hint: true },
    { label: '4', shift: '$', hint: true },
    { label: '5', shift: '%', hint: true },
    { label: '6', shift: '^', hint: true },
    { label: '7', shift: '&', hint: true },
    { label: '8', shift: '*', hint: true },
    { label: '9', shift: '(', alts: ['(', '[', '{'], hintText: '([{' },
    { label: '0', shift: ')', alts: [')', ']', '}'], hintText: ')]}' },
    { label: '-', shift: '_', alts: ['_', '=', '+'], hintText: '_=+' },
  ];

  export const SLASH_KEY: KeySpec = { label: '/', shift: '?', hint: true, punct: true };

  export const KO_ROWS: readonly (readonly KeySpec[])[] = [
    [
      { label: 'ㅂ', shift: 'ㅃ', latin: 'q', hint: true },
      { label: 'ㅈ', shift: 'ㅉ', latin: 'w', hint: true },
      { label: 'ㄷ', shift: 'ㄸ', latin: 'e', hint: true },
      { label: 'ㄱ', shift: 'ㄲ', latin: 'r', hint: true },
      { label: 'ㅅ', shift: 'ㅆ', latin: 't', hint: true },
      { label: 'ㅛ', latin: 'y' },
      { label: 'ㅕ', latin: 'u' },
      { label: 'ㅑ', latin: 'i' },
      { label: 'ㅐ', shift: 'ㅒ', latin: 'o', hint: true },
      { label: 'ㅔ', shift: 'ㅖ', latin: 'p', hint: true },
    ],
    [
      { label: 'ㅁ', latin: 'a' },
      { label: 'ㄴ', latin: 's' },
      { label: 'ㅇ', latin: 'd' },
      { label: 'ㄹ', latin: 'f' },
      { label: 'ㅎ', latin: 'g' },
      { label: 'ㅗ', latin: 'h' },
      { label: 'ㅓ', latin: 'j' },
      { label: 'ㅏ', latin: 'k', alts: [';', ':'], hintText: ';:' },
      { label: 'ㅣ', latin: 'l', alts: ["'", '"'], hintText: `'"` },
    ],
    [
      { label: 'ㅋ', latin: 'z' },
      { label: 'ㅌ', latin: 'x' },
      { label: 'ㅊ', latin: 'c' },
      { label: 'ㅍ', latin: 'v' },
      { label: 'ㅠ', latin: 'b' },
      { label: 'ㅜ', latin: 'n', alts: [',', '<'], hintText: ',<' },
      { label: 'ㅡ', latin: 'm', alts: ['.', '>'], hintText: '.>' },
    ],
  ];

  export const EN_ROWS: readonly (readonly KeySpec[])[] = [
    ['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'].map((k): KeySpec => ({ label: k, shift: k.toUpperCase(), latin: k })),
    [
      ...['a', 's', 'd', 'f', 'g', 'h', 'j'].map((k): KeySpec => ({ label: k, shift: k.toUpperCase(), latin: k })),
      { label: 'k', shift: 'K', latin: 'k', alts: [';', ':'], hintText: ';:' },
      { label: 'l', shift: 'L', latin: 'l', alts: ["'", '"'], hintText: `'"` },
    ],
    [
      ...['z', 'x', 'c', 'v', 'b'].map((k): KeySpec => ({ label: k, shift: k.toUpperCase(), latin: k })),
      { label: 'n', shift: 'N', latin: 'n', alts: [',', '<'], hintText: ',<' },
      { label: 'm', shift: 'M', latin: 'm', alts: ['.', '>'], hintText: '.>' },
    ],
  ];

  export function mathGlyph(s: string): string {
    return Array.from(s, (ch) => `${ch}\uFE0E`).join('');
  }

  export interface DisplayOpts {
    shiftActive: boolean;
    forceShift?: boolean;
    altIndex?: number | undefined;
    chordShift?: boolean;
  }

  export function displayOf(key: KeySpec, opts: DisplayOpts): string {
    if (opts.forceShift && key.alts && opts.altIndex !== undefined) return key.alts[opts.altIndex] ?? key.label;
    return (opts.forceShift || opts.shiftActive || opts.chordShift) && key.shift ? key.shift : key.label;
  }

  export function stackItems(key: KeySpec, shiftActive: boolean): readonly string[] {
    if (key.alts) return [key.label, ...key.alts];
    if (key.shift && !shiftActive) return [key.label, key.shift];
    return [displayOf(key, { shiftActive })];
  }

  export function popFold(_node: Element, { duration = 105 } = {}): TransitionConfig {
    return {
      duration,
      css: (t) => {
        const e = 1 - (1 - t) ** 3;
        return `opacity:${e};translate:0 ${(1 - e) * 10}px;scale:${0.9 + 0.1 * e} ${0.58 + 0.42 * e};`;
      },
    };
  }

  export function flipVerticalAxis(axis: 'up' | 'down', startY: number, clientY: number, kh: number): 'up' | 'down' {
    if (axis === 'down' && swipeUpShift(startY, clientY, false, kh)) return 'up';
    if (axis === 'up' && swipeDownFirst(startY, clientY, false, kh)) return 'down';
    return axis;
  }

  export interface VerticalStackArgs {
    axis: string;
    startY: number;
    clientY: number;
    wasSwiped: boolean;
    altCount: number;
    kh: number;
  }

  export function evalVerticalStack(args: VerticalStackArgs): { next: boolean; nextAlt: number } {
    const down = args.axis === 'down';
    const next = down
      ? swipeDownFirst(args.startY, args.clientY, args.wasSwiped, args.kh)
      : swipeUpShift(args.startY, args.clientY, args.wasSwiped, args.kh);
    const nextAlt = !down && args.altCount > 0 && next ? pickVerticalAltIndex(args.startY, args.clientY, args.altCount, args.kh) : 0;
    return { next, nextAlt };
  }
</script>

<script lang="ts">
  interface Props {
    id: string;
    keySpec: KeySpec;
    scrollTarget: ScrollTarget;
    shiftActive: boolean;
    charState: CharVisualState;
    charHandlers: CharHandlers;
    disabled: boolean;
    isMath?: boolean;
    extraClass?: string;
    ariaLabel?: string | undefined;
  }

  let {
    id,
    keySpec,
    scrollTarget,
    shiftActive,
    charState,
    charHandlers,
    disabled,
    isMath = false,
    extraClass = '',
    ariaLabel,
  }: Props = $props();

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
  onpointerdown={charHandlers.down(id, keySpec, scrollTarget)}
  onpointermove={charHandlers.move}
  onpointerup={charHandlers.up}
  onpointercancel={charHandlers.cancel}
  onlostpointercapture={charHandlers.cancel}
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
