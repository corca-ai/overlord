// How often, and for how long, a dashboard shows another state than the agent's own screen.
//
//   npx tsx scripts/state-accuracy.ts <minutes> <daemon url>...
//
// It follows the session stream as a dashboard does, reads every agent's screen once a second,
// and compares. It only reads. Screens are not kept; a disagreement is printed as it ends.
import { randomBytes } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';

type Shown = 'working' | 'needs_you' | 'idle';
interface Session {
  pane: string;
  agent: string;
  state: string;
  state_source: string | null;
}
interface Watched {
  since: number;
  shown: string;
  real: Shown;
}
interface Tally {
  samples: number;
  wrong: number;
  lags: number[];
}

/** What a screen says for itself; nothing where it does not tell. */
const SIGNS: Record<string, [Shown, RegExp][]> = {
  claude: [
    ['needs_you', /^\s*❯ 1\. .*\n(?:.*\n)*?\s*\d\. /m],
    ['working', /esc to interrupt|^\s*[·✢✳✶✻✽] \S.*… \(.*\)/m],
    ['idle', /^\s*❯/m],
  ],
  codex: [
    ['needs_you', /Would you like to |Press enter to confirm|enter to submit answer/],
    ['working', /esc to interrupt/],
    ['idle', /^› /m],
  ],
  agy: [
    ['needs_you', /Do you want to proceed|Yes, allow/],
    ['working', /esc to cancel|esc to interrupt/i],
    ['idle', /\? for shortcuts/],
  ],
  pi: [['working', /Working\.\.\.|esc(?:ape)? to interrupt/]],
};

function read(agent: string, text: string): Shown | null {
  const foot = text.trimEnd().split('\n').slice(-30).join('\n');
  return SIGNS[agent]?.find(([, sign]) => sign.test(foot))?.[0] ?? null;
}

const tallies = new Map<string, Tally>();
function tally(agent: string): Tally {
  const known = tallies.get(agent) ?? { samples: 0, wrong: 0, lags: [] };
  tallies.set(agent, known);
  return known;
}

class Host {
  private sessions: Session[] = [];
  private readonly apart = new Map<string, Watched>();
  private readonly url: string;
  private readonly viewer = randomBytes(16).toString('hex');

  constructor(url: string) {
    this.url = url;
  }

  /** Follows the stream, also after it breaks, as Node breaks one that is silent for 5 minutes. */
  async stay(signal: AbortSignal): Promise<void> {
    while (!signal.aborted) {
      await this.follow(signal).catch(() => {
        // Nothing is compared until a new stream tells the present states.
        this.sessions = [];
      });
      if (!signal.aborted) await sleep(1000);
    }
  }

  private async follow(signal: AbortSignal): Promise<void> {
    const response = await fetch(`${this.url}/api/sessions/live?viewer=${this.viewer}&every=5000`, { signal });
    if (!response.ok || !response.body) throw new Error(`${this.url}: HTTP ${response.status}`);
    let rest = '';
    for await (const chunk of response.body.pipeThrough(new TextDecoderStream())) {
      const events = (rest + chunk).split('\n\n');
      rest = events.pop() ?? '';
      for (const event of events) {
        const data = /^data: (.*)$/m.exec(event)?.[1];
        if (data) this.sessions = (JSON.parse(data) as { sessions: Session[] }).sessions;
      }
    }
  }

  async keep(): Promise<void> {
    await fetch(`${this.url}/api/sessions/keep?viewer=${this.viewer}&every=5000`);
  }

  private async compare(pane: string): Promise<void> {
    const before = this.sessions.find((s) => s.pane === pane);
    const response = await fetch(`${this.url}/api/screen?pane=${encodeURIComponent(pane)}&lines=500`);
    const session = this.sessions.find((s) => s.pane === pane);
    // Both have to be of the same moment.
    if (!response.ok || !session || session.state !== before?.state) return;
    const real = read(session.agent, ((await response.json()) as { text: string }).text);
    if (real) this.judge(session, real);
  }

  private judge(session: Session, real: Shown): void {
    const { pane, agent, state } = session;
    const count = tally(agent);
    count.samples++;
    const open = this.apart.get(pane);
    if (state !== real) {
      count.wrong++;
      if (!open) this.apart.set(pane, { since: Date.now(), shown: state, real });
      return;
    }
    if (!open) return;
    this.apart.delete(pane);
    const seconds = (Date.now() - open.since) / 1000;
    count.lags.push(seconds);
    const at = new Date(open.since).toLocaleTimeString('en-GB');
    console.log(`${at} ${pane} ${agent}: shown ${open.shown}, really ${open.real}, for ${seconds.toFixed(1)} s`);
  }

  async look(): Promise<void> {
    await Promise.allSettled(this.sessions.filter((s) => SIGNS[s.agent]).map((s) => this.compare(s.pane)));
  }

  finish(): void {
    for (const [pane, { since, shown, real }] of this.apart) {
      const seconds = ((Date.now() - since) / 1000).toFixed(0);
      console.log(`${pane}: still shown ${shown}, really ${real}, after ${seconds} s`);
    }
  }
}

async function main(): Promise<void> {
  const [minutes = '5', ...urls] = process.argv.slice(2);
  const hosts = urls.map((url) => new Host(url.replace(/\/$/, '')));
  const stop = new AbortController();
  const end = Date.now() + Number(minutes) * 60_000;
  const streams = hosts.map((host) => host.stay(stop.signal));
  for (let round = 1; Date.now() < end; round++) {
    await sleep(1000);
    if (round % 20 === 0) await Promise.allSettled(hosts.map((host) => host.keep()));
    await Promise.all(hosts.map((host) => host.look()));
  }
  stop.abort();
  await Promise.all(streams);
  for (const host of hosts) host.finish();
  for (const [agent, { samples, wrong, lags }] of tallies) {
    const middle = lags.sort((a, b) => a - b)[Math.floor(lags.length / 2)];
    const lag = middle === undefined ? 'no changes' : `${lags.length} disagreements, median ${middle.toFixed(1)} s`;
    console.log(`${agent}: right in ${(100 - (wrong / samples) * 100).toFixed(2)} % of ${samples} looks; ${lag}`);
  }
}

await main();
