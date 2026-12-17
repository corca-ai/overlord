<script lang="ts">
  import Spark from './Spark.svelte';
  import { diskGauge, diskLabel, type Metrics } from './metrics';

  let { metrics, now, stale }: { metrics: Metrics | null; now: number; stale: boolean } = $props();
  const disk = $derived(stale ? null : metrics?.disk ?? null);
  const free = $derived(disk ? diskLabel(disk.available) : '—');
  const gauge = $derived(diskGauge(disk));
  const title = $derived(disk
    ? `Home free · ${free} of ${diskLabel(disk.total)}`
    : 'Home free · unavailable' + (stale ? ' · offline' : ''));
</script>

{#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
  <Spark {label} {key} {now} showLabel={true} {metrics} {stale} />
{/each}
<span class="disk" class:stale role="img" aria-label={title} {title}>
  <span class="level" style:width={gauge.used + '%'} style:background={gauge.color}></span>
  <span class="label" data-short={disk ? "~" : "—"}>~ free</span>
  <span class="value">{free}</span>
</span>

<style>
  .disk {
    container-type: inline-size;
    flex: 0 1 calc(36px * var(--ui-scale, 1));
    position: relative;
    display: grid;
    align-items: center;
    min-width: 0;
    height: calc(18px * var(--ui-scale, 1));
    background: oklch(0.155 0.008 250);
    font-family: var(--mono);
    text-shadow: 0 1px 2px oklch(0.1 0.01 250);
    letter-spacing: 0;
    line-height: 1;
    overflow: hidden;
  }
  .disk::after {
    content: '';
    position: absolute;
    inset: 0;
    box-shadow: inset 1px 1px 2px oklch(0.08 0.006 250 / 0.85), inset -1px -1px 0 oklch(0.34 0.012 250 / 0.55);
  }
  .level { position: absolute; inset: 0 auto 0 0; }
  .label { position: absolute; top: 7%; left: 3px; font-size: min(22cqi, calc(7px * var(--ui-scale, 1))); color: var(--fg-muted); }
  .value { position: relative; justify-self: end; align-self: end; padding: 0 3px 1px; font-size: min(21cqi, calc(8px * var(--ui-scale, 1))); color: var(--fg); white-space: nowrap; }
  .stale { opacity: .4; }
  @container (width < 29px) {
    .value { display: none; }
    .label { font-size: 0; }
    .label::before { content: attr(data-short); font-size: 8px; }
  }
</style>
