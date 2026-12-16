<script lang="ts">
  import Spark from './Spark.svelte';
  import { diskLabel, type Metrics } from './metrics';

  let { metrics, now, stale }: { metrics: Metrics | null; now: number; stale: boolean } = $props();
  const disk = $derived(metrics?.disk);
  const free = $derived(disk ? diskLabel(disk.available) : '—');
  const percent = $derived(disk ? disk.available / disk.total * 100 : 0);
  const title = $derived((disk
    ? `Disk space available · ${free} of ${diskLabel(disk.total)} (${Math.round(percent)}%)`
    : 'Disk space unavailable') + (stale ? ' · offline' : ''));
</script>

{#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
  <Spark {label} {key} {now} showLabel={true} {metrics} {stale} />
{/each}
<span class="disk" class:stale role="img" aria-label={title} {title}>
  <span class="level" style:width={percent + '%'}></span>
  <span class="label">DISK FREE</span>
  <span class="value">{free}</span>
</span>

<style>
  .disk {
    container-type: inline-size;
    flex: 1;
    position: relative;
    display: grid;
    align-items: center;
    min-width: 0;
    height: calc(22px * var(--ui-scale, 1));
    background: oklch(0.155 0.008 250);
    font-family: var(--mono);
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
  .level { position: absolute; inset: 0 auto 0 0; background: oklch(0.39 0.055 165); }
  .label { position: absolute; top: 7%; left: 3px; font-size: min(14cqi, calc(8px * var(--ui-scale, 1))); color: var(--fg-muted); }
  .value { position: relative; justify-self: end; align-self: end; padding: 0 3px 1px; font-size: min(16cqi, calc(10px * var(--ui-scale, 1))); color: var(--fg); white-space: nowrap; }
  .stale { opacity: .4; }
  @container (width < 50px) {
    .label { display: none; }
    .value { place-self: center; padding: 0; font-size: min(24cqi, calc(10px * var(--ui-scale, 1))); }
  }
  @container (width < 31px) {
    .value { display: none; }
    .label { display: block; font-size: 0; }
    .label::before { content: 'D'; font-size: 8px; }
  }
</style>
