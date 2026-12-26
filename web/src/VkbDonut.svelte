<script lang="ts">
  import { MOVE_MS } from './swipe-motion';
  import { onDestroy } from 'svelte';
  import type { TransitionConfig } from 'svelte/transition';
  import type { Direction } from './direction-pad';
  import { spaceDirection } from './vkb-gesture';
  import type { KeySpec } from './vkb-symbols';
  import { repeater } from './key-repeat';
  import { POPUP_DELAY_MS } from './VkbKey.svelte';

  interface Props {
    disabled: boolean;
    hudOpen?: boolean;
    onarrow: (dir: Direction) => unknown;
  }

  interface NubContact {
    id: number;
    startX: number;
    startY: number;
    dir: Direction | null;
  }

  let { disabled, hudOpen = $bindable(false), onarrow }: Props = $props();
  const repeat = repeater();

  let nubEl = $state<HTMLButtonElement>();
  let nubActive = $state(false);
  let nubDir = $state<Direction | null>(null);
  let nubPadX = $state(0);
  let nubPadY = $state(0);

  let nubContact: NubContact | null = null;
  let nubDelay: ReturnType<typeof setTimeout> | undefined;
  let nubTick: ReturnType<typeof setInterval> | undefined;
  let nubHudTimer: ReturnType<typeof setTimeout> | undefined;

  function nubRingFold(_node: Element, { duration = MOVE_MS } = {}): TransitionConfig {
    return {
      duration,
      css: (t) => {
        const e = 1 - (1 - t) ** 3;
        return `opacity:${e};transform:translate(-50%, 50%) scale(${0.08 + 0.92 * e});`;
      },
    };
  }

  function donutSector(startDeg: number, endDeg: number, rIn: number, rOut: number): string {
    const gap = 5;
    const rad = (d: number): number => (d * Math.PI) / 180;
    const deg = (r: number): number => (r * 180) / Math.PI;
    const dOut = deg(Math.asin(gap / 2 / rOut));
    const dIn = deg(Math.asin(gap / 2 / rIn));
    const p = (r: number, d: number): string => `${(100 + r * Math.cos(rad(d))).toFixed(2)} ${(100 + r * Math.sin(rad(d))).toFixed(2)}`;
    return `M ${p(rOut, startDeg + dOut)} A ${rOut} ${rOut} 0 0 1 ${p(rOut, endDeg - dOut)} L ${p(rIn, endDeg - dIn)} A ${rIn} ${rIn} 0 0 0 ${p(rIn, startDeg + dIn)} Z`;
  }

  const NUB_SECTORS: readonly { dir: Direction; path: string; x: number; y: number; arrow: string }[] = [
    { dir: 'Up', path: donutSector(-135, -45, 38, 92), x: 100, y: 35, arrow: '↑' },
    { dir: 'Right', path: donutSector(-45, 45, 38, 92), x: 165, y: 100, arrow: '→' },
    { dir: 'Down', path: donutSector(45, 135, 38, 92), x: 100, y: 165, arrow: '↓' },
    { dir: 'Left', path: donutSector(135, 225, 38, 92), x: 35, y: 100, arrow: '←' },
  ];

  function isNubKey(key: KeySpec): boolean {
    return key.latin === 'g' || key.latin === 'v' || key.latin === 'b';
  }

  export function isNear(e: PointerEvent, key: KeySpec, keyHeight: number): boolean {
    if (!isNubKey(key) || !nubEl) return false;
    const r = nubEl.getBoundingClientRect();
    if (r.width === 0) return false;
    return Math.hypot(e.clientX - (r.left + r.width / 2), e.clientY - (r.top + r.height / 2)) <= Math.max(26, keyHeight * 0.65);
  }

  function stopNubRepeat(): void {
    clearTimeout(nubDelay);
    clearInterval(nubTick);
    nubDelay = undefined;
    nubTick = undefined;
  }

  export function clear(): void {
    stopNubRepeat();
    clearTimeout(nubHudTimer);
    nubHudTimer = undefined;
    nubContact = null;
    nubActive = false;
    hudOpen = false;
    nubDir = null;
    nubPadX = 0;
    nubPadY = 0;
  }

  export function showHud(): void {
    nubActive = true;
    hudOpen = true;
  }

  function startNubDirection(dir: Direction | null, getDir: () => Direction | null): void {
    stopNubRepeat();
    nubDir = dir;
    if (!dir) return;
    onarrow(dir);
    nubDelay = setTimeout(() => {
      nubTick = setInterval(() => {
        const cur = getDir();
        if (disabled || !cur) { stopNubRepeat(); return; }
        repeat(() => onarrow(cur));
      }, 75);
    }, 320);
  }

  interface CharNubMove {
    dx: number;
    dy: number;
    prevDir: Direction | null;
    keyHeight: number;
    alreadyNub: boolean;
    getDir: () => Direction | null;
  }

  export function moveFromChar(opts: CharNubMove): { engaged: boolean; dir: Direction | null } {
    const deadZone = Math.max(16, opts.keyHeight * 0.38);
    const next = spaceDirection(opts.dx, opts.dy, opts.prevDir, deadZone);
    if (!opts.alreadyNub && next === null) return { engaged: false, dir: opts.prevDir };
    if (!opts.alreadyNub) nubActive = true;
    nubPadX = Math.max(-5, Math.min(5, opts.dx / 5));
    nubPadY = Math.max(-5, Math.min(5, opts.dy / 5));
    if (next !== opts.prevDir) startNubDirection(next, opts.getDir);
    return { engaged: true, dir: next };
  }

  function nubDown(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
    if (disabled) return;
    const target = e.currentTarget as HTMLElement | null;
    try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
    clear();
    nubContact = { id: e.pointerId, startX: e.clientX, startY: e.clientY, dir: null };
    nubActive = true;
    nubHudTimer = setTimeout(() => {
      if (nubContact?.id === e.pointerId) hudOpen = true;
    }, POPUP_DELAY_MS);
  }

  function nubMove(e: PointerEvent): void {
    const c = nubContact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    if (disabled) { clear(); return; }
    const dx = e.clientX - c.startX;
    const dy = e.clientY - c.startY;
    const next = spaceDirection(dx, dy, c.dir, 16);
    nubPadX = Math.max(-5, Math.min(5, dx / 5));
    nubPadY = Math.max(-5, Math.min(5, dy / 5));
    if (next && !hudOpen) hudOpen = true;
    if (next === c.dir) return;
    c.dir = next;
    startNubDirection(next, () => nubContact?.dir ?? null);
  }

  function nubUp(e: PointerEvent): void {
    if (nubContact?.id === e.pointerId) {
      e.preventDefault();
      clear();
    }
  }

  function nubCancel(e: PointerEvent): void {
    if (nubContact?.id === e.pointerId) clear();
  }

  $effect(() => {
    if (disabled) clear();
  });

  onDestroy(clear);
</script>

<button
  type="button"
  class="vkb-nub"
  bind:this={nubEl}
  class:active={nubActive}
  class:engaged={nubDir !== null}
  aria-label="TrackPoint arrow pad · hold near G, V, B or drag nub"
  {disabled}
  style:transform={`translate(calc(-50% + ${nubPadX}px), calc(50% + ${nubPadY}px))`}
  onpointerdown={nubDown}
  onpointermove={nubMove}
  onpointerup={nubUp}
  onpointercancel={nubCancel}
  onlostpointercapture={nubCancel}
></button>
{#if hudOpen}
  <div class="vkb-nub-ring" transition:nubRingFold aria-hidden="true">
    <svg viewBox="0 0 200 200">
      {#each NUB_SECTORS as sec (sec.dir)}
        <g class="vkb-ring-sec" class:on={nubDir === sec.dir}>
          <path d={sec.path} />
          <text x={sec.x} y={sec.y} text-anchor="middle" dominant-baseline="central">{sec.arrow}</text>
        </g>
      {/each}
    </svg>
  </div>
{/if}
