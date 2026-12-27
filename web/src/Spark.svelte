<script lang="ts">
  import { bucket, interpolate } from './metrics';
  import type { Metrics } from './metrics';
  interface Props { showLabel: boolean; label: string; key: 'cpu' | 'gpu' | 'mem'; metrics: Metrics | null; stale: boolean; now: number }
  let { label, key, metrics, stale, now, showLabel }: Props = $props();
  const POINTS = 120; // 30 s per point across the retained hour
  const MAX_GAP = 2; // cover 60 s idle sampling (+ jitter) without bridging sleep gaps
  const anchor = $derived(!stale ? (metrics?.samples.at(-1)?.at ?? now) : now);
  const values = $derived(metrics ? interpolate(bucket(metrics.samples, key, POINTS, metrics.capacity, anchor), MAX_GAP) : []);
  const latest = $derived(metrics?.samples.at(-1)?.[key] ?? null);
  const area = $derived(values.reduce((d, v, i) => {
    if (v === null) return d;
    const y = ((100 - v) / 100) * 16;
    const start = i === 0 || values[i - 1] === null;
    const end = i === values.length - 1 || values[i + 1] === null;
    return d + (start ? `M${i} 16L${i} ${y}` : `L${i} ${y}`) + (end ? (start ? 'h1V16Z' : 'V16Z') : '');
  }, ''));
  const title = $derived(`${label} ${latest === null ? 'n/a' : Math.round(latest) + '%'} · last hour, 5 s samples`);
</script>

<span class="spark {key}" class:stale role="img" aria-label={title} {title}>
  <span class="plot">
    {#if showLabel}<span class="k"><span class="k-full">{label}</span><span class="k-short" aria-hidden="true">{label.slice(0, 1)}</span></span>{/if}
    <svg viewBox="0 0 {POINTS} 16" preserveAspectRatio="none" aria-hidden="true"><path class="a" d={area} /></svg>
  </span>
</span>

<style>
  .spark { position:relative; display:flex; align-items:baseline; min-width:0; font-family:var(--mono); font-size:calc(10px * var(--ui-scale, 1)); line-height:1; color:var(--dim); }
  .plot { position:relative; flex:1; min-width:0; height:calc(var(--stat-height, 22px) * var(--ui-scale, 1)); box-sizing:border-box; background:var(--ground); overflow:hidden; }
  .plot::after { content:''; position:absolute; inset:0; pointer-events:none; z-index:2; box-shadow:inset 1px 1px 2px var(--shadow), inset -1px -1px 0 oklch(from var(--surface-press) l c h / 0.55); }
  .k { position:absolute; top:2px; left:3px; z-index:1; font-family:var(--mono); font-weight:600; font-size:calc(8px * var(--ui-scale, 1)); line-height:1; color:var(--fg-muted); text-shadow:0 1px 2px oklch(from var(--ground) l c h / 0.85); pointer-events:none; }
  .k-short { display:none; }
  :global([data-side='compact']) .k-full { display:none; }
  :global([data-side='compact']) .k-short { display:inline; }
  svg { display:block; width:100%; height:100%; }
  .a { fill:var(--plot); }
  .stale { opacity:.4; }
</style>
