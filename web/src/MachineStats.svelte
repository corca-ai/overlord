<script lang="ts">
  import Spark from './Spark.svelte';
  import { diskGauge, diskLabel, type Metrics } from './metrics';

  // `labels`: each figure names itself; off where a heading above names the columns.
  let { metrics, now, stale, labels = true }: { metrics: Metrics | null; now: number; stale: boolean; labels?: boolean } = $props();
  const disk = $derived(metrics?.disk ?? null);
  const free = $derived(disk ? diskLabel(disk.available) : '—');
  const gauge = $derived(diskGauge(disk));
  const title = $derived((disk
    ? `Disk space available · ${free} of ${diskLabel(disk.total)} (${Math.round(gauge.used)}% used)`
    : 'Disk space unavailable') + (stale ? ' · offline' : ''));
</script>

{#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
  <Spark {label} {key} {now} showLabel={labels} {metrics} {stale} />
{/each}
<span class="disk" class:plain={!labels} class:stale role="img" aria-label={title} {title}>
  <span class="level" style:width={gauge.used + '%'} style:background={gauge.color}></span>
  {#if labels}<span class="label">SSD</span>{/if}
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
    height: calc(var(--stat-height, 22px) * var(--ui-scale, 1));
    background: var(--ground);
    font-family: var(--mono);
    text-shadow: 0 1px 2px oklch(from var(--ground) l c h / 0.7);
    letter-spacing: 0;
    line-height: 1;
    overflow: hidden;
  }
  .disk::after {
    content: '';
    position: absolute;
    inset: 0;
    box-shadow: inset 1px 1px 2px var(--shadow), inset -1px -1px 0 oklch(from var(--surface-press) l c h / 0.55);
  }
  /* A bar along the foot, so the fill never runs behind the figures. */
  .level { position: absolute; inset: auto auto 0 0; height: calc(4px * var(--ui-scale, 1)); }
  .label { position: absolute; top: 2px; left: 3px; font-weight: 600; font-size: min(22cqi, calc(8px * var(--ui-scale, 1))); color: var(--fg-muted); }
  .value { position: relative; justify-self: end; align-self: end; padding: 0 3px calc(4px * var(--ui-scale, 1)); font-size: min(21cqi, calc(8px * var(--ui-scale, 1))); color: var(--fg); white-space: nowrap; }
  .plain .level { height: calc(2px * var(--ui-scale, 1)); }
  .plain .value { align-self: center; padding-bottom: calc(1px * var(--ui-scale, 1)); font-size: min(24cqi, calc(9px * var(--ui-scale, 1))); }
  .stale { opacity: .4; }
  @container (width < 29px) {
    .value { display: none; }
    .label { font-size: 0; }
    .label::before { content: 'S'; font-size: 8px; }
  }
</style>
