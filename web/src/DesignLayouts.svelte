<script lang="ts">
  import CreateTerminal from './CreateTerminal.svelte';
  import PaneTree from './PaneTree.svelte';
  import Preview from './Preview.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import Spark from './Spark.svelte';
  import {
    ATLAS_CODE_SHOWN,
    ATLAS_HTML_SHOWN,
    ATLAS_MARKDOWN_SHOWN,
    ATLAS_METRICS,
    ATLAS_NOW,
    ATLAS_PEERS,
    ATLAS_QUOTAS,
    ATLAS_ROWS,
  } from './design-fixtures';

  interface Props {
    section: 'desktop-workspace' | 'create-modal';
  }

  let { section }: Props = $props();
  let sideMode = $state<'full' | 'compact' | 'rail'>('compact');
  let panelKind = $state<'html' | 'markdown' | 'code'>('html');
  let selectedPane = $state('mac-studio%1');

  const sideWidth = $derived(sideMode === 'rail' ? 40 : sideMode === 'compact' ? 172 : 340);
  const shown = $derived(
    panelKind === 'html' ? ATLAS_HTML_SHOWN : panelKind === 'markdown' ? ATLAS_MARKDOWN_SHOWN : ATLAS_CODE_SHOWN,
  );
  const noop = (): void => {};
  const noopMove = (): Promise<boolean> => Promise.resolve(false);
</script>

{#if section === 'desktop-workspace'}
  <div class="ws-wrap" data-capture="desktop-workspace">
    <div class="ws-controls">
      <div class="seg" role="group" aria-label="Sidebar mode">
        <span class="seg-lbl">Sidebar</span>
        {#each ['full', 'compact', 'rail'] as const as m (m)}
          <button type="button" class:on={sideMode === m} onclick={() => { sideMode = m; }}>{m}</button>
        {/each}
      </div>
      <div class="seg" role="group" aria-label="Right panel">
        <span class="seg-lbl">Right panel</span>
        {#each [['html', 'HTML (Picker)'], ['markdown', 'Markdown'], ['code', 'Code']] as const as [k, lbl] (k)}
          <button type="button" class:on={panelKind === k} onclick={() => { panelKind = k; }}>{lbl}</button>
        {/each}
      </div>
    </div>

    <div class="desktop-frame">
      <aside class="desk-side" data-side={sideMode} style:flex={`0 0 ${sideWidth}px`}>
        {#if sideMode === 'full'}
          <QuotaBar snapshots={ATLAS_QUOTAS} now={ATLAS_NOW} columns="104px repeat(4, minmax(0, 1fr))" />
          <div class="list-divider" aria-hidden="true"></div>
        {/if}
        <div class="desk-list">
          <PaneTree
            rows={[...ATLAS_ROWS]}
            peers={[...ATLAS_PEERS]}
            knownHosts={new Set(ATLAS_PEERS.map((p) => p.name))}
            onlineHosts={new Set(['mac-studio', 'macbook-pro'])}
            now={ATLAS_NOW}
            codexAccounts={{ 'mac-studio': 1 }}
            selected={selectedPane}
            busy={false}
            rail={sideMode === 'rail'}
            onopen={(peer, pane) => { selectedPane = peer.name + pane; }}
            onmove={noopMove}
            oncreate={noop}
          >
            {#snippet machineStats(peer)}
              {#each [['CPU', 'cpu'], ['GPU', 'gpu'], ['MEM', 'mem']] as const as [label, key] (key)}
                <Spark {label} {key} now={ATLAS_NOW} showLabel={true} metrics={ATLAS_METRICS[peer.name] ?? null} stale={peer.name === 'mac-mini'} />
              {/each}
            {/snippet}
            {#snippet machineStatus(peer)}
              {#if peer.name === 'mac-mini'}<span>offline</span>{/if}
            {/snippet}
          </PaneTree>
        </div>
        <div class="desk-foot">
          <button type="button" class="desk-gear" aria-label="Settings">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <circle cx="12" cy="12" r="3" />
              <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l-.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
            </svg>
          </button>
        </div>
      </aside>

      <div class="desk-term">
        <div class="term-line dim">mac-studio ~/projects/overlord (feat/design-atlas)</div>
        <div class="term-line">$ claude</div>
        <div class="term-line accent">● Editing web/src/DesignAtlas.svelte</div>
        <div class="term-line">  - Added OKLCH token swatches and interactive desktop split</div>
        <div class="term-line">  - Opened <span class="link-like">docs/status.html</span> in right side panel</div>
        <div class="term-line ok">✓ 154 frontend tests + 100 Rust tests passed</div>
        <div class="term-line prompt">❯ <span class="caret"></span></div>
      </div>

      <div class="desk-panel">
        <Preview
          {shown}
          cwd="/Users/dev/projects/overlord"
          initialPreview={panelKind !== 'code'}
          onclose={noop}
        />
      </div>
    </div>
  </div>
{:else}
  <div class="create-frame" data-capture="create-modal">
    <CreateTerminal
      host="mac-studio"
      kind="pane"
      basis={ATLAS_ROWS[0]!.s}
      panes={ATLAS_ROWS.filter((r) => r.h.name === 'mac-studio').map((r) => r.s)}
      inline={true}
      onclose={noop}
      oncreate={() => Promise.resolve()}
    />
  </div>
{/if}

<style>
  .ws-wrap {
    width: min(1180px, calc(100vw - 48px));
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .ws-controls {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }
  .seg {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px;
    border-radius: 8px;
    background: var(--bg);
    border: 1px solid var(--line);
  }
  .seg-lbl {
    padding: 0 6px;
    font-size: 10px;
    color: var(--dim);
    text-transform: uppercase;
  }
  .seg button {
    padding: 4px 8px;
    border-radius: 5px;
    font-size: 11px;
    color: var(--fg-muted);
  }
  .seg button.on {
    background: var(--surface-hi);
    color: var(--fg);
    font-weight: 600;
  }
  .desktop-frame {
    height: 460px;
    display: flex;
    border-radius: 14px;
    border: 1px solid var(--line-strong);
    background: var(--termbg);
    overflow: hidden;
    box-shadow: 0 18px 44px color-mix(in oklch, var(--shade) 55%, transparent);
  }
  .desk-side {
    display: flex;
    flex-direction: column;
    background: var(--bg);
    border-right: 1px solid var(--line);
    min-width: 0;
  }
  .desk-list {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 4px 0;
  }
  .desk-foot {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 5px 0;
    border-top: 1px solid var(--line);
    background: var(--bg);
  }
  .desk-gear {
    width: 28px;
    height: 28px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 7px;
    background: var(--row);
    color: var(--dim);
  }
  .desk-term {
    flex: 1;
    min-width: 220px;
    padding: 16px 14px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    font: 12px/1.55 var(--mono);
    background: var(--termbg);
    color: var(--fg);
  }
  .term-line.dim {
    color: var(--dim);
  }
  .term-line.accent {
    color: var(--work);
  }
  .term-line.ok {
    color: var(--ind-work);
  }
  .link-like {
    border-bottom: 1px solid var(--work);
    color: var(--fg);
  }
  .prompt {
    margin-top: 8px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .caret {
    display: inline-block;
    width: 7px;
    height: 14px;
    background: var(--work);
  }
  .desk-panel {
    position: relative;
    flex: 0 0 46%;
    min-width: 260px;
    border-left: 1px solid var(--line);
    overflow: hidden;
  }
  .create-frame {
    position: relative;
    width: 390px;
    height: 460px;
    border-radius: 20px;
    border: 1px solid var(--line-strong);
    background: var(--bg);
    overflow: hidden;
    box-shadow: 0 18px 44px color-mix(in oklch, var(--shade) 55%, transparent);
    transform: translateZ(0);
  }
</style>
