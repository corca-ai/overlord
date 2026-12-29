<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { TransitionConfig } from 'svelte/transition';
  import type { ArrowPad } from './arrow-pad.svelte.ts';
  import type { Direction } from './direction-pad';
  import { MOVE_MS } from './swipe-motion';
  import { grab } from './vkb-touch';

  interface Props {
    pad: ArrowPad;
    disabled: boolean;
  }
  let { pad, disabled }: Props = $props();
  let nub = $state<HTMLButtonElement>();
  $effect(() => {
    pad.centre = () => {
      const box = nub?.getBoundingClientRect();
      return box?.width ? { x: box.left + box.width / 2, y: box.top + box.height / 2 } : null;
    };
  });
  onDestroy(() => { pad.centre = () => null; });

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
</script>

<button
  type="button"
  class="vkb-nub"
  bind:this={nub}
  class:active={pad.active}
  class:engaged={pad.direction !== null}
  aria-label="TrackPoint arrow pad · hold near G, V, B or drag nub"
  {disabled}
  style:transform={`translate(calc(-50% + ${pad.x}px), calc(50% + ${pad.y}px))`}
  onpointerdown={(e) => { if (grab(e, disabled)) pad.down(e); }}
  onpointermove={(e) => { if (pad.move(e)) e.preventDefault(); }}
  onpointerup={(e) => { if (pad.up(e)) e.preventDefault(); }}
  onpointercancel={(e) => { pad.up(e); }}
  onlostpointercapture={(e) => { pad.up(e); }}
></button>
{#if pad.open}
  <div class="vkb-nub-ring" transition:nubRingFold aria-hidden="true">
    <svg viewBox="0 0 200 200">
      {#each NUB_SECTORS as sec (sec.dir)}
        <g class="vkb-ring-sec" class:on={pad.direction === sec.dir}>
          <path d={sec.path} />
          <text x={sec.x} y={sec.y} text-anchor="middle" dominant-baseline="central">{sec.arrow}</text>
        </g>
      {/each}
    </svg>
  </div>
{/if}
