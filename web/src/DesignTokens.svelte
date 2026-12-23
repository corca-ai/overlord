<script lang="ts">
  import AgentIcon from './AgentIcon.svelte';
  import DesignFigure from './DesignFigure.svelte';
  import DragOverlay from './DragOverlay.svelte';
  import FlipLine from './FlipLine.svelte';
  import type { DropTarget } from './pane-drop';
  import QuotaBar from './QuotaBar.svelte';
  import MachineStats from './MachineStats.svelte';
  import { resolveColor, tokenSources } from './design-tokens';
  import { ATLAS_FLIP_SAMPLES, ATLAS_METRICS, ATLAS_NOW, ATLAS_QUOTAS, ATLAS_ROWS, ATLAS_TOKEN_GROUPS } from './design-fixtures';

  interface Props {
    section: 'tokens' | 'primitives';
    theme: 'dark' | 'light';
  }

  let { section, theme }: Props = $props();
  let copiedToken = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  let flipIndex = $state(0);
  let sampleScale = $state(1);

  const AGENTS = [
    { agent: 'claude', label: 'Claude', account: 0 },
    { agent: 'codex', label: 'Codex #1', account: 1 },
    { agent: 'codex', label: 'Codex #2', account: 2 },
    { agent: 'agy', label: 'Agy', account: 0 },
    { agent: 'pi', label: 'Pi', account: 0 },
    { agent: 'go', label: 'Go', account: 0 },
    { agent: 'shell', label: 'Shell', account: 0 },
    { agent: 'aider', label: 'Unrecognized', account: 0 },
  ] as const;

  const DRAGS = [
    { title: 'Drag over a pane', note: 'Dropping swaps the two panes', phase: 'dragging', target: true },
    { title: 'Drag over nothing', note: 'Dropping returns the pane', phase: 'dragging', target: false },
    { title: 'Drop in progress', note: 'Waiting for tmux to swap', phase: 'settling', target: true },
  ] as const;
  let dragWidth = $state(0);
  const dragBox = $derived({ left: 0, top: 88, width: dragWidth, height: 40 });
  const dragTarget = $derived<DropTarget>({
    row: { host: 'mac-studio', pane: '%2', window: '1', live: true, label: 'runtime-core', box: dragBox, windowBox: dragBox, joinRight: 0 },
    mode: 'swap',
    box: dragBox,
    label: 'Swap with runtime-core',
    insideWindow: false,
  });

  const TYPE_SCALE = [
    { name: 'Context', size: 36, bold: true, sample: 'mac-studio:work.0.0 claude' },
    { name: 'Heading', size: 15, bold: true, sample: 'Overlord Mesh · 3/3 hosts online' },
    { name: 'Body', size: 13, bold: false, sample: 'Streaming live terminal snapshots with adaptive PTY columns' },
    { name: 'Tabular', size: 12, bold: false, sample: '00:48 · 76% · 128×42 · 64 GB · 3/3' },
  ] as const;

  const sources = tokenSources();
  const source = (name: string): string => {
    const from = sources.get(name);
    return from ? `from ${from}` : 'seed';
  };
  const channels = (name: string, inTheme: Props['theme']): string => {
    const [l, c, h] = resolveColor(`var(${name})`, inTheme).slice(6, -1).split(' ').map(Number);
    return `${l?.toFixed(3)} ${c?.toFixed(3)} ${((h ?? 0) % 360).toFixed(0).padStart(3)}`;
  };

  function copyVar(name: string): void {
    void navigator.clipboard?.writeText(`var(${name})`).catch(() => {});
    copiedToken = name;
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => { copiedToken = ''; }, 1000);
  }
</script>

{#snippet scaleControl()}
  <label class="scale">
    <span>ui-scale {sampleScale.toFixed(2)}×</span>
    <input type="range" min="0.85" max="1.3" step="0.05" bind:value={sampleScale} />
  </label>
{/snippet}

{#snippet flipControl()}
  <button type="button" class="atlas-btn on" onclick={() => { flipIndex = (flipIndex + 1) % ATLAS_FLIP_SAMPLES.length; }}>Flip line ↻</button>
{/snippet}

{#if section === 'tokens'}
  <div class="atlas-grid" data-area="tokens" data-capture="tokens">
    {#each ATLAS_TOKEN_GROUPS as group, i (group.title)}
      <DesignFigure num={`1.${i + 1}`} title={group.title} note={group.rule}>
        <ul class="rows">
          {#each group.tokens as tok (tok.name)}
            <li>
              <button type="button" class="token" onclick={() => { copyVar(tok.name); }} title={`Copy var(${tok.name})`}>
                <span class="chip" style:background={`var(${tok.name})`}></span>
                <span class="meta">
                  <strong>{copiedToken === tok.name ? 'Copied' : tok.name}</strong>
                  <span>{tok.role}</span>
                </span>
                <span class="meta value">
                  <code>{channels(tok.name, theme)}</code>
                  <span>{source(tok.name)}</span>
                </span>
              </button>
            </li>
          {/each}
        </ul>
      </DesignFigure>
    {/each}

    <DesignFigure num="1.7" title="Type scale" span="full" controls={scaleControl}>
      <div class="rows" style:--ui-scale={sampleScale}>
        {#each TYPE_SCALE as t (t.name)}
          <div class="atlas-grid type-row">
            <span class="type-tag"><span>{t.name}</span><span>{t.size}px</span></span>
            <span class="atlas-rest sample" class:bold={t.bold} style:font-size={`calc(${t.size}px * var(--ui-scale, 1))`}>{t.sample}</span>
          </div>
        {/each}
      </div>
    </DesignFigure>
  </div>
{:else}
  <div class="atlas-grid" data-area="primitives" data-capture="primitives">
    <DesignFigure num="2.1" title="Agent icons" note="Idle, then working">
      <ul class="rows">
        {#each AGENTS as a (`${a.agent}-${a.account}`)}
          <li class="agent">
            <span>{a.label}</span>
            <AgentIcon agent={a.agent} account={a.account} working={false} />
            <AgentIcon agent={a.agent} account={a.account} working={true} />
          </li>
        {/each}
      </ul>
    </DesignFigure>

    <DesignFigure num="2.2" title="Telemetry and quotas" note="Live host, stale host, quota table">
      <div class="rows">
        {#each [['Live', 'mac-studio'], ['Stale', 'mac-mini']] as const as [label, host] (host)}
          <div class="spark-row">
            <span>{label}</span>
            <MachineStats now={ATLAS_NOW} metrics={ATLAS_METRICS[host] ?? null} stale={label === 'Stale'} />
          </div>
        {/each}
      </div>
      <div class="quota">
        <QuotaBar snapshots={ATLAS_QUOTAS} now={ATLAS_NOW} columns="114px repeat(4, minmax(0, 1fr))" />
      </div>
    </DesignFigure>

    <DesignFigure num="2.3" title="Motion and notices" controls={flipControl}>
      <div class="rows">
        <div class="flip"><FlipLine ticker={true} text={ATLAS_FLIP_SAMPLES[flipIndex] ?? ''} /></div>
      </div>
      <div class="banner-stage" data-theme="dark">
        <div class="terminal-context atlas-ctx">
          <strong>mac-studio:0.0 <span class="agent-name claude">claude</span></strong>
          <span>overlord feat/design-atlas</span>
        </div>
      </div>
      <div class="connection-notice atlas-notice" role="status">mac-mini · tailnet offline · retrying in 8s</div>
    </DesignFigure>

    {#each DRAGS as d, i (d.title)}
      <DesignFigure num={`2.${i + 4}`} title={d.title} note={d.note}>
        <div class="atlas-frame" style:--frame-h="144px">
          <div class="atlas-stage" bind:clientWidth={dragWidth}>
            <DragOverlay
              phase={d.phase}
              ghost={{ width: dragWidth - 48, height: 40, dx: 0, dy: 0, msgLeft: 6 }}
              source={ATLAS_ROWS[0]!}
              preview={d.target ? dragTarget : null}
              returning={false}
              x={24}
              y={44}
            />
          </div>
        </div>
      </DesignFigure>
    {/each}
  </div>
{/if}

<style>
  /* One row pattern for every table: 48px high, hairline above, no boxes. */
  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .rows > * {
    min-height: 48px;
    border-top: 1px solid var(--line);
  }
  .token {
    display: grid;
    grid-template-columns: var(--unit) minmax(0, 1fr) auto;
    column-gap: var(--gutter);
    align-items: center;
    width: 100%;
    height: 47px;
    text-align: left;
  }
  .token:hover {
    background: var(--row);
  }
  .token:focus-visible {
    outline: 2px solid var(--work);
  }
  .chip {
    box-shadow: var(--raised);
    align-self: stretch;
    border-right: 1px solid var(--line);
  }
  .meta {
    display: flex;
    flex-direction: column;
    line-height: 16px;
  }
  .meta span {
    color: var(--dim);
  }
  .token code {
    font: inherit;
    white-space: pre;
  }
  .value {
    text-align: right;
  }
  .scale {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .type-row {
    align-items: center;
    row-gap: 0;
    padding: 12px 0;
  }
  .type-tag {
    display: grid;
    grid-template-columns: calc(2 * var(--unit) + var(--gutter)) 1fr;
    column-gap: var(--gutter);
    color: var(--dim);
  }
  .type-tag span:first-child {
    color: var(--fg-muted);
  }
  .sample {
    min-width: 0;
    line-height: 1.3;
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }
  .sample.bold {
    font-weight: 700;
  }
  .agent {
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--unit) var(--unit);
    column-gap: var(--gutter);
    align-items: center;
    justify-items: center;
  }
  .agent > span:first-child {
    justify-self: start;
  }
  .spark-row {
    display: flex;
    align-items: center;
    gap: var(--gutter);
  }
  .spark-row > span {
    flex: none;
    width: calc(2 * var(--unit));
  }
  .spark-row :global(.spark) {
    flex: 1;
  }
  .quota {
    margin-top: 24px;
  }
  .flip {
    display: grid;
    align-items: center;
    color: var(--fg-muted);
  }
  .banner-stage {
    position: relative;
    height: 144px;
    margin-top: 24px;
    background: var(--ground);
    border-block: 1px solid var(--line);
    overflow: hidden;
  }
  .atlas-ctx {
    top: 50%;
    transform: translateY(-50%);
  }
  .atlas-ctx strong {
    font-size: 24px;
  }
  .atlas-ctx > span {
    font-size: 14px;
  }
  .atlas-notice {
    position: relative;
    inset: auto;
    margin-top: 24px;
  }
</style>
