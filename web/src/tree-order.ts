import type { Held, Peer, Session } from './protocol';
/** What the list is divided by. The sessions are the same either way. */
export type Grouping = 'machine' | 'project';
function paneOrder(a: Session, b: Session): number {
  return (
    a.position.top - b.position.top || a.position.left - b.position.left || Number(a.paneIndex) - Number(b.paneIndex)
  );
}
const GROUPING = 'overlord-grouping';
export function loadGrouping(): Grouping {
  try {
    return localStorage.getItem(GROUPING) === 'project' ? 'project' : 'machine';
  } catch {
    return 'machine';
  }
}
export function saveGrouping(grouping: Grouping): void {
  try {
    localStorage.setItem(GROUPING, grouping);
  } catch {
    // It holds until the page is closed.
  }
}
/** By name; the sessions without a project come last. */
function projectOrder(a: string, b: string): number {
  if (a === b) return 0;
  if (!a || !b) return a ? -1 : 1;
  return a < b ? -1 : 1;
}
export function treeOrder<T extends { h: Peer; s: Session }>(
  rows: readonly T[],
  peers: readonly Peer[],
  grouping: Grouping = 'machine',
): T[] {
  const machines = new Map(peers.map((peer, index) => [peer.name, index]));
  return [...rows].sort(
    (a, b) =>
      (grouping === 'project' ? projectOrder(a.s.project, b.s.project) : 0) ||
      (machines.get(a.h.name) ?? 0) - (machines.get(b.h.name) ?? 0) ||
      (a.s.tmuxSession < b.s.tmuxSession ? -1 : a.s.tmuxSession > b.s.tmuxSession ? 1 : 0) ||
      Number(a.s.windowIndex) - Number(b.s.windowIndex) ||
      paneOrder(a.s, b.s),
  );
}

export function loopNeighbor<T>(items: readonly T[], index: number, direction: -1 | 1): T | undefined {
  if (items.length < 2 || index < 0 || index >= items.length) return undefined;
  return items[(index + direction + items.length) % items.length];
}
export function selectionDirection(current: number, target: number): -1 | 0 | 1 {
  return current < 0 || target < 0 || current === target ? 0 : target > current ? 1 : -1;
}

export interface TreeGroup<T> {
  key: string;
  title: string;
  /** The machine this group is, or nothing if it is a project. */
  host: Peer | null;
  hasLive: boolean;
  /** Messages kept here for agents that have ended. */
  held: number;
  sessions: { name: string; windows: { index: string; name: string; children: T[] }[] }[];
}

function getOrCreate<K, V>(map: Map<K, V>, key: K, create: () => V): V {
  let val = map.get(key);
  if (val === undefined) {
    val = create();
    map.set(key, val);
  }
  return val;
}

export function groupMachines<T extends { h: Peer; s: Session; live: boolean }>(
  peers: readonly Peer[],
  rows: readonly T[],
): TreeGroup<T>[] {
  const byHost = new Map<string, Map<string, Map<string, T[]>>>();
  const liveHosts = new Set<string>();
  for (const r of rows) {
    if (r.live) liveHosts.add(r.h.name);
    const sessMap = getOrCreate(byHost, r.h.name, () => new Map());
    const winMap = getOrCreate(sessMap, r.s.tmuxSession, () => new Map());
    getOrCreate(winMap, r.s.windowIndex, () => [] as T[]).push(r);
  }
  return peers.map((host) => {
    const sessMap = byHost.get(host.name);
    const sessions = sessMap
      ? [...sessMap.entries()]
          .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
          .map(([name, winMap]) => ({
            name,
            windows: [...winMap.entries()]
              .sort(([a], [b]) => Number(a) - Number(b))
              .map(([index, children]) => {
                children.sort((a, b) => paneOrder(a.s, b.s));
                return { index, name: children[0]!.s.windowName, children };
              }),
          }))
      : [];
    return { key: host.name, title: host.name, host, hasLive: liveHosts.has(host.name), held: 0, sessions };
  });
}

/** One plain list of sessions for each project, in the order `treeOrder` walks through them. */
export function groupProjects<T extends { h: Peer; s: Session; live: boolean }>(
  peers: readonly Peer[],
  rows: readonly T[],
  held: readonly Held[] = [],
): TreeGroup<T>[] {
  const projects = new Map<string, T[]>();
  for (const row of treeOrder(rows, peers, 'project')) getOrCreate(projects, row.s.project, () => [] as T[]).push(row);
  // Such an agent may have been the last of its project.
  for (const { project } of held) getOrCreate(projects, project, () => [] as T[]);
  const inOrder = [...projects].sort(([a], [b]) => projectOrder(a, b));
  return inOrder.map(([project, children]) => ({
    key: `project:${project}`,
    title: project || 'No project',
    host: null,
    hasLive: children.some((row) => row.live),
    held: held.reduce((sum, h) => sum + (h.project === project ? h.count : 0), 0),
    sessions: [{ name: '', windows: [{ index: '', name: '', children }] }],
  }));
}
