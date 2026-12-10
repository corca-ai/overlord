<script lang="ts">
  import AgentIcon from './AgentIcon.svelte';
  import FlipLine from './FlipLine.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import Spark from './Spark.svelte';
  import { ATLAS_FLIP_SAMPLES, ATLAS_METRICS, ATLAS_NOW, ATLAS_QUOTAS, ATLAS_TOKEN_GROUPS } from './design-fixtures';

  interface Props {
    section: 'tokens' | 'primitives';
  }

  let { section }: Props = $props();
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
  ] as const;

  function copyVar(name: string): void {
    void navigator.clipboard?.writeText(`var(${name})`).catch(() => {});
    copiedToken = name;
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => { copiedToken = ''; }, 1000);
  }
</script>

{#if section === 'tokens'}
  <div class="tokens-wrap" data-capture="tokens">
    {#each ATLAS_TOKEN_GROUPS as group (group.title)}
      <div class="token-group">
        <h3>{group.title}</h3>
        <div class="swatch-grid">
          {#each group.tokens as tok (tok.name)}
            <button type="button" class="swatch-card" onclick={() => { copyVar(tok.name); }} title={`Copy var(${tok.name})`}>
              <span class="swatch-chip" style:background={`var(${tok.name})`}></span>
              <span class="swatch-meta">
                <strong>{copiedToken === tok.name ? 'Copied!' : tok.name}</strong>
                <span class="swatch-role">{tok.role}</span>
                <code>dark {tok.dark}</code>
                <code>light {tok.light}</code>
              </span>
            </button>
          {/each}
        </div>
      </div>
    {/each}

    <div class="token-group">
      <div class="typo-head">
        <h3>Typography &amp; Scale (Inconsolata Nerd Font Mono)</h3>
        <label class="scale-ctrl">
          <span>ui-scale: {sampleScale.toFixed(2)}×</span>
          <input type="range" min="0.85" max="1.3" step="0.05" bind:value={sampleScale} />
        </label>
      </div>
      <div class="typo-box" style:--ui-scale={sampleScale}>
        <div class="typo-row"><span class="typo-tag">Context 36px</span><strong class="t-ctx">mac-studio:work.0.0 claude</strong></div>
        <div class="typo-row"><span class="typo-tag">Heading 15px</span><strong class="t-h1">Overlord Mesh · 3/3 hosts online</strong></div>
        <div class="typo-row"><span class="typo-tag">Body 13px</span><span class="t-body">Streaming live terminal snapshots with adaptive PTY columns</span></div>
        <div class="typo-row"><span class="typo-tag">Tabular 12px</span><span class="t-num">00:48 · 76% · 128×42 · 64 GB · 3/3</span></div>
      </div>
    </div>
  </div>
{:else}
  <div class="primitives-grid" data-capture="primitives">
    <div class="prim-card">
      <h3>Agent Icons (Idle vs Working)</h3>
      <div class="agent-matrix">
        {#each AGENTS as a (`${a.agent}-${a.account}`)}
          <div class="agent-cell">
            <div class="agent-pair">
              <AgentIcon agent={a.agent} account={a.account} working={false} />
              <AgentIcon agent={a.agent} account={a.account} working={true} />
            </div>
            <span>{a.label}</span>
          </div>
        {/each}
      </div>
    </div>

    <div class="prim-card">
      <h3>Telemetry Sparklines &amp; Quota Bar</h3>
      <div class="spark-row">
        <span class="prim-tag">Live</span>
        {#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
          <Spark {label} {key} now={ATLAS_NOW} showLabel={true} metrics={ATLAS_METRICS['mac-studio'] ?? null} stale={false} />
        {/each}
      </div>
      <div class="spark-row">
        <span class="prim-tag">Stale</span>
        {#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
          <Spark {label} {key} now={ATLAS_NOW} showLabel={true} metrics={ATLAS_METRICS['mac-mini'] ?? null} stale={true} />
        {/each}
      </div>
      <div class="quota-box">
        <QuotaBar snapshots={ATLAS_QUOTAS} now={ATLAS_NOW} columns="110px repeat(4, minmax(0, 1fr))" />
      </div>
    </div>

    <div class="prim-card">
      <div class="flip-head">
        <h3>FlipLine (90° Flip &amp; Ticker)</h3>
        <button type="button" class="mini-btn" onclick={() => { flipIndex = (flipIndex + 1) % ATLAS_FLIP_SAMPLES.length; }}>Flip line ↻</button>
      </div>
      <div class="flip-demo">
        <FlipLine ticker={true} text={ATLAS_FLIP_SAMPLES[flipIndex] ?? ''} />
      </div>
      <h3>Switch Banner &amp; Connection Notice</h3>
      <div class="banner-stage">
        <div class="terminal-context atlas-ctx">
          <strong>mac-studio:0.0 <span class="agent-name claude">claude</span></strong>
          <span>overlord feat/design-atlas</span>
        </div>
      </div>
      <div class="notice-stage">
        <div class="connection-notice atlas-notice" role="status">mac-mini · tailnet offline · retrying in 8s</div>
      </div>
    </div>
  </div>
{/if}

<style>
  .tokens-wrap {
    width: min(1180px, calc(100vw - 48px));
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 18px;
    border-radius: 14px;
    border: 1px solid var(--line-strong);
    background: var(--bg);
  }
  .token-group h3,
  .prim-card h3 {
    margin: 0 0 10px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--dim);
  }
  .swatch-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(195px, 1fr));
    gap: 8px;
  }
  .swatch-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px;
    border-radius: 8px;
    background: var(--row);
    border: 1px solid var(--line);
    text-align: left;
    transition: border-color 120ms ease;
  }
  .swatch-card:hover {
    border-color: var(--work);
  }
  .swatch-chip {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 6px;
    border: 1px solid var(--tone-80-10-a16);
  }
  .swatch-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .swatch-meta strong {
    font-size: 12px;
    color: var(--fg);
  }
  .swatch-role {
    font-size: 10px;
    color: var(--fg-muted);
  }
  .swatch-meta code {
    font-size: 10px;
    color: var(--dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .typo-head,
  .flip-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 10px;
  }
  .typo-head h3,
  .flip-head h3 {
    margin: 0;
  }
  .scale-ctrl {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
    color: var(--fg-muted);
  }
  .typo-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: 8px;
    background: var(--termbg);
    border: 1px solid var(--line);
  }
  .typo-row {
    display: flex;
    align-items: baseline;
    gap: 12px;
    overflow: hidden;
  }
  .typo-tag,
  .prim-tag {
    flex: none;
    width: 88px;
    font-size: 10px;
    color: var(--dim);
  }
  .t-ctx {
    font-size: calc(24px * var(--ui-scale, 1));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .t-h1 {
    font-size: calc(15px * var(--ui-scale, 1));
  }
  .t-body {
    font-size: calc(13px * var(--ui-scale, 1));
    color: var(--fg-muted);
  }
  .t-num {
    font-size: calc(12px * var(--ui-scale, 1));
    font-variant-numeric: tabular-nums;
    color: var(--work);
  }
  .primitives-grid {
    width: min(1180px, calc(100vw - 48px));
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
    gap: 16px;
  }
  .prim-card {
    padding: 16px;
    border-radius: 14px;
    border: 1px solid var(--line-strong);
    background: var(--bg);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .agent-matrix {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(84px, 1fr));
    gap: 10px;
  }
  .agent-cell {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 10px 6px;
    border-radius: 8px;
    background: var(--row);
    font-size: 10px;
    color: var(--dim);
  }
  .agent-pair {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .spark-row {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .spark-row :global(.spark) {
    flex: 1;
  }
  .quota-box {
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .mini-btn {
    padding: 4px 9px;
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg);
    font-size: 11px;
  }
  .flip-demo {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--row);
    font-size: 12px;
    color: var(--fg-muted);
  }
  .banner-stage {
    position: relative;
    height: 92px;
    border-radius: 8px;
    background: var(--termbg);
    border: 1px solid var(--line);
    overflow: hidden;
  }
  .atlas-ctx {
    top: 50%;
    transform: translateY(-50%);
    padding: 12px;
  }
  .atlas-ctx strong {
    font-size: 20px;
  }
  .atlas-ctx > span {
    font-size: 13px;
  }
  .notice-stage {
    position: relative;
    height: 36px;
  }
  .atlas-notice {
    position: relative;
    top: 0;
    left: 0;
    right: 0;
  }
</style>
