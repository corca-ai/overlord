<script lang="ts">
  import PaneTree from './PaneTree.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import Spark from './Spark.svelte';
  import { ATLAS_METRICS, ATLAS_NOW, ATLAS_PEERS, ATLAS_QUOTAS, ATLAS_ROWS } from './design-fixtures';

  interface Props {
    capture?: string;
  }
  let { capture = 'dashboard-mobile' }: Props = $props();
  const noop = (): void => {};
  const noopMove = (): Promise<boolean> => Promise.resolve(false);
</script>

<div class="phone-frame" data-capture={capture}>
  <div class="phone-screen">
    <QuotaBar snapshots={ATLAS_QUOTAS} now={ATLAS_NOW} columns="118px repeat(4, minmax(0, 1fr))" />
    <div class="list-divider" aria-hidden="true"></div>
    <div class="atlas-list-scroll">
      <PaneTree
        rows={[...ATLAS_ROWS]}
        peers={[...ATLAS_PEERS]}
        knownHosts={new Set(ATLAS_PEERS.map((p) => p.name))}
        onlineHosts={new Set(['mac-studio', 'macbook-pro'])}
        now={ATLAS_NOW}
        codexAccounts={{ 'mac-studio': 1 }}
        selected="mac-studio%1"
        busy={false}
        onopen={noop}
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
  </div>
</div>

<style>
  .phone-frame {
    width: 390px;
    height: 500px;
    border-radius: 20px;
    border: 1px solid var(--line-strong);
    background: var(--bg);
    overflow: hidden;
    box-shadow: 0 18px 44px color-mix(in oklch, var(--shade) 55%, transparent);
    transform: translateZ(0);
  }
  .phone-screen {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .atlas-list-scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 6px 0;
  }
</style>
