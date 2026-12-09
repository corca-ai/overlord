<script lang="ts">
  import { bucket } from './metrics';
  import type { Metrics } from './metrics';
  interface Props { showLabel: boolean; label: string; key: 'cpu' | 'gpu' | 'mem'; metrics: Metrics | null; stale: boolean; now: number }
  let { label, key, metrics, stale, now, showLabel }: Props = $props();
  const POINTS = 120; // 30 s per point across the retained hour
  const anchor = $derived(!stale ? (metrics?.samples.at(-1)?.at ?? now) : now);
  const values = $derived(metrics ? bucket(metrics.samples, key, POINTS, metrics.capacity, anchor) : []);
  const latest = $derived(metrics?.samples.at(-1)?.[key] ?? null);
  // Separate subpaths at missing samples instead of drawing a false silhouette across a gap.
  const area = $derived(values.reduce((d, v, i) => {
    if (v === null) return d;
    const y = ((100 - v) / 100) * 16;
    const start = i === 0 || values[i - 1] === null;
    const end = i === values.length - 1 || values[i + 1] === null;
    return d + (start ? `M${i} 16L${i} ${y}` : `L${i} ${y}`) + (end ? (start ? 'h1V16Z' : 'V16Z') : '');
  }, ''));
  const title = $derived(`${label} ${latest === null ? 'n/a' : Math.round(latest) + '%'} · last hour, 5 s samples`);
</script>

<span class="spark {key}" class:stale title={title}>
  <span class="plot">
    {#if showLabel}<span class="k"><span class="k-full">{label}</span><span class="k-short" aria-hidden="true">{label.slice(0, 1)}</span></span>{/if}
    <svg viewBox="0 0 {POINTS} 16" preserveAspectRatio="none" aria-hidden="true"><path class="a" d={area} /></svg>
  </span>
</span>

<style>
  .spark { position:relative; display:flex; align-items:baseline; min-width:0; font-family:var(--mono); font-size:calc(10px * var(--ui-scale, 1)); line-height:1; color:var(--dim); }
  .plot { position:relative; flex:1; min-width:0; height:calc(22px * var(--ui-scale, 1)); box-sizing:border-box; background:var(--tone-15p5-8); overflow:hidden; }
  .plot::after { content:''; position:absolute; inset:0; pointer-events:none; z-index:2; box-shadow:inset 1px 1px 2px color-mix(in oklch, var(--shade) 85%, transparent), inset -1px -1px 0 var(--tone-34-12-a55); }
  .k { position:absolute; top:2px; left:3px; z-index:1; font-family:var(--mono); font-weight:600; font-size:calc(8px * var(--ui-scale, 1)); line-height:1; color:var(--fg-muted); text-shadow:0 1px 2px var(--tone-15-10-a85); pointer-events:none; }
  .k-short { display:none; }
  :global([data-side='compact']) .k-full { display:none; }
  :global([data-side='compact']) .k-short { display:inline; }
  svg { display:block; width:100%; height:100%; }
  .a { fill:var(--tone-46-13); }
  .stale { opacity:.4; }
</style>
