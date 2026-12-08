export interface PaneRef {
  host: { name: string; url: string };
  pane: string;
}

const MAX_WARM_PANES = 6;

const paneKey = (p: PaneRef): string => `${p.host.url}|${p.pane}`;

/** Moves `active` to the front of the LRU warm-pane pool, capping memory to `limit` mounted panes. */
export function touchWarmPanes<T extends PaneRef>(pool: readonly T[], active: T, limit = MAX_WARM_PANES): T[] {
  const key = paneKey(active);
  return [active, ...pool.filter((item) => paneKey(item) !== key)].slice(0, limit);
}

/** Combines active/animating faces with warm background panes without duplicates. */
export function mergeVisiblePages<T extends PaneRef>(visible: readonly T[], pool: readonly T[]): T[] {
  const seen = new Set(visible.map(paneKey));
  const out = [...visible];
  for (const item of pool) {
    const key = paneKey(item);
    if (!seen.has(key)) {
      seen.add(key);
      out.push(item);
    }
  }
  return out;
}
