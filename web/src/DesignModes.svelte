<script lang="ts">
  import DesignDashboard from './DesignDashboard.svelte';
  import type { Scheme } from './theme';

  const SCHEMES: readonly { scheme: Scheme; label: string }[] = [
    { scheme: 'light', label: 'Light' },
    { scheme: 'dark', label: 'Dark' },
  ];
  const LADDER = ['--termbg', '--bg', '--row', '--surface', '--surface-hi', '--surface-press', '--line-strong'] as const;
  const INKS = [
    { name: '--fg', note: 'Primary ink' },
    { name: '--fg-muted', note: 'Muted ink' },
    { name: '--dim', note: 'Secondary ink' },
  ] as const;
  const STATES = [
    { name: '--work', note: 'working' },
    { name: '--need', note: 'needs you' },
    { name: '--err', note: 'error' },
    { name: '--ind-work', note: 'running' },
  ] as const;
</script>

<div class="modes" data-capture="light-dark">
  {#each SCHEMES as { scheme, label } (scheme)}
    <div class="mode-frame" data-theme={scheme} data-mode={scheme}>
      <h3>{label}</h3>
      <div class="mode-body">
        <DesignDashboard capture={`light-dark-${scheme}`} />
        <div class="mode-specimens">
          <div class="ladder">
            {#each LADDER as name (name)}
              <span class="step" style:background={`var(${name})`} title={name}></span>
            {/each}
          </div>
          <div class="inks">
            {#each INKS as ink (ink.name)}
              <p style:color={`var(${ink.name})`}><code>{ink.name}</code> {ink.note}: the quick brown fox 0123</p>
            {/each}
            <p class="on-surface"><code>--dim</code> on --bg: secondary text</p>
          </div>
          <div class="states">
            {#each STATES as state (state.name)}
              <span style:color={`var(${state.name})`}>{state.note}</span>
            {/each}
          </div>
          <div class="actions">
            <button type="button" class="primary">Primary</button>
            <button type="button" class="shortcut">Shortcut</button>
            <button type="button" class="toggle">Toggle on</button>
            <button type="button" class="plain">Plain</button>
          </div>
        </div>
      </div>
    </div>
  {/each}
</div>

<style>
  .modes {
    display: flex;
    flex-wrap: nowrap;
    overflow-x: auto;
    gap: 20px;
    align-items: flex-start;
  }
  .mode-frame {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
    border-radius: 16px;
    border: 1px solid var(--line-strong);
    background: var(--termbg);
    color: var(--fg);
    font-family: var(--mono);
  }
  .mode-frame h3 {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--fg-muted);
  }
  .mode-body {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .mode-specimens {
    width: 390px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .ladder {
    display: flex;
    border-radius: 8px;
    overflow: hidden;
    border: 1px solid var(--line-strong);
  }
  .step {
    flex: 1;
    height: 32px;
  }
  .inks p {
    margin: 0 0 6px;
    font-size: 12px;
  }
  .inks code {
    font-size: 11px;
  }
  .inks .on-surface {
    padding: 6px 8px;
    border-radius: 6px;
    background: var(--bg);
    color: var(--dim);
  }
  .states {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 14px;
    font-size: 12px;
    font-weight: 600;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .actions button {
    min-height: 32px;
    padding: 0 12px;
    border-radius: 7px;
    font: 600 12px/1 var(--mono);
  }
  .primary {
    background: var(--accent-bg);
    color: var(--accent-fg);
  }
  .shortcut {
    background: var(--shortcut-bg);
    color: var(--shortcut-fg);
  }
  .toggle {
    background: var(--tone-32-60);
    color: var(--work);
    box-shadow: inset 0 0 0 1px var(--tone-70-160-a45);
  }
  .plain {
    background: var(--surface);
    color: var(--fg-muted);
  }
</style>
