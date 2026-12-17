import { SvelteMap } from 'svelte/reactivity';
import { backoffMs, isHostFailed, metricsPollInterval, type Host } from './host-state';
import { merge, parseMetrics, type Metrics } from './metrics';
import { api } from './protocol';

export class MetricsPoller {
  readonly readings = new SvelteMap<string, Metrics>();
  private readonly visible: () => boolean;
  private readonly focused: () => boolean;

  constructor(visible: () => boolean, focused: () => boolean) {
    this.visible = visible;
    this.focused = focused;
  }

  // The history and its cursor survive a gap. A session 304 cannot revalidate a disk reading.
  invalidate(h: Host): void {
    if (h.metricsRequest) h.metricsRequest = 'history';
    const last = this.readings.get(h.name);
    if (last?.disk) this.readings.set(h.name, { ...last, disk: null });
  }

  pause(h: Host): void {
    clearTimeout(h.metricsTimer);
    h.metricsTimer = undefined;
    this.invalidate(h);
  }

  async poll(h: Host): Promise<void> {
    clearTimeout(h.metricsTimer);
    h.metricsTimer = undefined;
    if (!this.visible() || h.metricsRequest) return;
    h.metricsRequest = 'active';
    const last = this.readings.get(h.name) ?? null;
    try {
      const next = parseMetrics(await api(h.url, `/api/metrics?since=${last?.samples.at(-1)?.seq ?? 0}`));
      const current = h.metricsRequest === 'active' && this.visible() && !isHostFailed(h);
      this.readings.set(h.name, merge(last, current ? next : { ...next, disk: null }));
    } catch {
      this.invalidate(h);
    } finally {
      h.metricsRequest = null;
    }
    if (!this.visible()) return;
    const delay = h.error ? backoffMs(h.fails) : metricsPollInterval(this.focused());
    h.metricsTimer = setTimeout(() => {
      void this.poll(h);
    }, delay);
  }
}
