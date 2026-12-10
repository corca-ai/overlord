<script lang="ts">
  import { untrack } from 'svelte';
  import DesignDashboard from './DesignDashboard.svelte';
  import DesignLayouts from './DesignLayouts.svelte';
  import DesignModes from './DesignModes.svelte';
  import DesignTokens from './DesignTokens.svelte';
  import DesignTerminals from './DesignTerminals.svelte';
  import Preview from './Preview.svelte';
  import SettingsModal from './SettingsModal.svelte';
  import VirtualKeyboard from './VirtualKeyboard.svelte';
  import VkbArcMenu from './VkbArcMenu.svelte';
  import { loadLocalSettings } from './settings';
  import { followTheme, normalizeTheme, THEME_MODES, type ThemeMode } from './theme';
  import {
    ATLAS_ARC_GEO,
    ATLAS_ARC_LEFT_GEO,
    ATLAS_CODE_SHOWN,
    ATLAS_HTML_SHOWN,
    ATLAS_MARKDOWN_SHOWN,
    ATLAS_SETTINGS,
  } from './design-fixtures';

  const AREAS = [
    { id: 'desktop-workspace', label: 'Desktop Workspace' },
    { id: 'light-dark', label: 'Light & Dark' },
    { id: 'terminal-recordings', label: 'Terminal recordings' },
    { id: 'tokens', label: 'Tokens & Type' },
    { id: 'primitives', label: 'Primitives & Banners' },
    { id: 'dashboard-mobile', label: 'Mobile Dashboard' },
    { id: 'keyboard-arc', label: 'Keyboard & Arc' },
    { id: 'html-preview', label: 'HTML Picker' },
    { id: 'markdown-preview', label: 'Markdown' },
    { id: 'code-editor', label: 'CodeMirror' },
    { id: 'settings-modal', label: 'Settings' },
    { id: 'create-modal', label: 'Create Terminal' },
  ] as const;

  const params = new URLSearchParams(location.search);
  let only = $state(params.get('only') ?? '');
  const captureMode = params.get('capture') === '1';
  let mode = $state<ThemeMode>(normalizeTheme(params.get('theme') ?? loadLocalSettings().theme));
  let atlasSettings = $state({ ...ATLAS_SETTINGS, theme: untrack(() => mode) });
  $effect(() => followTheme(mode));
  // The board's own atlas, when the daemon was started with OVERLORD_BOARD (its address ends at the board's /agent-company/).
  let boardAtlas = $state('');
  void fetch('/api/peers')
    .then((r) => r.json())
    .then((peers: { board?: unknown }) => {
      if (typeof peers.board === 'string' && peers.board) boardAtlas = `${peers.board}design/`;
    })
    .catch(() => undefined);
  let settingsDesktop = $state(false);
  let arcHand = $state<'right' | 'left'>('right');
  let arcIndex = $state(1);
  let arcCancelled = $state(false);
  const visible = (id: string): boolean => !only || only === id;

  function focusArea(id: string): void {
    only = id;
    const url = id ? `?only=${encodeURIComponent(id)}` : location.pathname;
    history.replaceState({}, '', url);
  }

  const noop = (): void => {};
</script>

<div class="atlas-page" class:solo={Boolean(only)} class:capture={captureMode}>
  {#if !only}
    <header class="atlas-topbar">
      <div class="atlas-title">
        <strong>Overlord Design Atlas</strong>
        <span>Live production components, OKLCH tokens, and desktop/mobile layouts</span>
      </div>
      <nav class="atlas-nav" aria-label="Atlas areas">
        {#each AREAS as area (area.id)}
          <a href={`?only=${area.id}`} onclick={(e) => { e.preventDefault(); focusArea(area.id); }}>{area.label}</a>
        {/each}
        <span class="atlas-mode" role="group" aria-label="Atlas appearance">
          {#each THEME_MODES as m (m)}
            <button type="button" class:on={mode === m} aria-pressed={mode === m} onclick={() => { mode = m; atlasSettings = { ...atlasSettings, theme: m }; }}>{m}</button>
          {/each}
        </span>
        {#if boardAtlas}<a href={`${boardAtlas}?theme=${mode === 'system' ? '' : mode}`.replace(/\?theme=$/, '')}>Board atlas</a>{/if}
        <a class="atlas-home" href="/">← App</a>
      </nav>
    </header>
  {:else if !captureMode}
    <div class="atlas-solo-bar">
      <button type="button" onclick={() => { focusArea(''); }}>← All areas</button>
      <span>{only}</span>
    </div>
  {/if}

  <main class="atlas-grid">
    {#if visible('desktop-workspace')}
      <section class="atlas-section full" data-area="desktop-workspace">
        <div class="atlas-sec-head">
          <h2>Desktop Workspace (3-Stage Sidebar + Side-by-Side Panel)</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('desktop-workspace'); }}>Focus</button>{/if}
        </div>
        <DesignLayouts section="desktop-workspace" />
      </section>
    {/if}

    {#if visible('light-dark')}
      <section class="atlas-section full" data-area="light-dark">
        <div class="atlas-sec-head">
          <h2>Light &amp; Dark (same specimens, scoped data-theme frames)</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('light-dark'); }}>Focus</button>{/if}
        </div>
        <DesignModes />
      </section>
    {/if}

    {#if visible('terminal-recordings')}
      <section class="atlas-section full" data-area="terminal-recordings">
        <div class="atlas-sec-head"><h2>Terminal recordings</h2></div>
        <DesignTerminals />
      </section>
    {/if}

    {#if visible('tokens')}
      <section class="atlas-section full" data-area="tokens">
        <div class="atlas-sec-head">
          <h2>OKLCH Color Tokens &amp; Typography</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('tokens'); }}>Focus</button>{/if}
        </div>
        <DesignTokens section="tokens" />
      </section>
    {/if}

    {#if visible('primitives')}
      <section class="atlas-section full" data-area="primitives">
        <div class="atlas-sec-head">
          <h2>Icons, Telemetry, FlipLine &amp; Banners</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('primitives'); }}>Focus</button>{/if}
        </div>
        <DesignTokens section="primitives" />
      </section>
    {/if}

    {#if visible('dashboard-mobile')}
      <section class="atlas-section" data-area="dashboard-mobile">
        <div class="atlas-sec-head">
          <h2>Dashboard (Mobile 390px)</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('dashboard-mobile'); }}>Focus</button>{/if}
        </div>
        <DesignDashboard />
      </section>
    {/if}

    {#if visible('keyboard-arc')}
      <section class="atlas-section" data-area="keyboard-arc">
        <div class="atlas-sec-head">
          <h2>Virtual Keyboard &amp; Spacebar Arc Menu</h2>
          <div class="head-acts">
            {#if !captureMode}
              <button type="button" class:on={arcHand === 'right'} onclick={() => { arcHand = arcHand === 'right' ? 'left' : 'right'; }}>{arcHand === 'right' ? 'Right thumb' : 'Left thumb'}</button>
              <button type="button" onclick={() => { arcIndex = (arcIndex + 1) % 3; }}>Item {arcIndex + 1}/3</button>
              <button type="button" class:on={arcCancelled} onclick={() => { arcCancelled = !arcCancelled; }}>Cancel</button>
            {/if}
            {#if !only}<button type="button" onclick={() => { focusArea('keyboard-arc'); }}>Focus</button>{/if}
          </div>
        </div>
        <div class="phone-frame kbd-frame" data-capture="keyboard-arc">
          <div class="phone-screen kbd-screen">
            <div class="mock-term-area">
              <div class="mock-term-line dim">$ cargo test --release</div>
              <div class="mock-term-line ok">test result: ok. 100 passed; 0 failed</div>
              <div class="mock-term-line">$ _</div>
            </div>
            <div class="vkb-dock atlas-vkb-dim">
              <VirtualKeyboard
                disabled={false}
                control={false}
                oncontrol={noop}
                oncopy={noop}
                onpaste={noop}
                onhide={noop}
                ontext={noop}
                onkey={noop}
                oncompose={noop}
              />
            </div>
            <VkbArcMenu geo={arcHand === 'right' ? ATLAS_ARC_GEO : ATLAS_ARC_LEFT_GEO} activeIndex={arcIndex} outOfTrack={arcCancelled} />
          </div>
        </div>
      </section>
    {/if}

    {#if visible('html-preview')}
      <section class="atlas-section" data-area="html-preview">
        <div class="atlas-sec-head">
          <h2>HTML Preview &amp; Element Picker (⌘⇧I)</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('html-preview'); }}>Focus</button>{/if}
        </div>
        <div class="phone-frame" data-capture="html-preview">
          <div class="phone-screen rel-scope">
            <Preview shown={ATLAS_HTML_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={true} onclose={noop} />
          </div>
        </div>
      </section>
    {/if}

    {#if visible('markdown-preview')}
      <section class="atlas-section" data-area="markdown-preview">
        <div class="atlas-sec-head">
          <h2>Markdown Preview (MathJax + Tables)</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('markdown-preview'); }}>Focus</button>{/if}
        </div>
        <div class="phone-frame tall" data-capture="markdown-preview">
          <div class="phone-screen rel-scope">
            <Preview shown={ATLAS_MARKDOWN_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={true} onclose={noop} />
          </div>
        </div>
      </section>
    {/if}

    {#if visible('code-editor')}
      <section class="atlas-section" data-area="code-editor">
        <div class="atlas-sec-head">
          <h2>CodeMirror 6 Editor</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('code-editor'); }}>Focus</button>{/if}
        </div>
        <div class="phone-frame tall" data-capture="code-editor">
          <div class="phone-screen rel-scope">
            <Preview shown={ATLAS_CODE_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={false} onclose={noop} />
          </div>
        </div>
      </section>
    {/if}

    {#if visible('settings-modal')}
      <section class="atlas-section" data-area="settings-modal">
        <div class="atlas-sec-head">
          <h2>Settings Modal</h2>
          <div class="head-acts">
            {#if !captureMode}
              <button type="button" class:on={!settingsDesktop} onclick={() => { settingsDesktop = false; }}>Mobile</button>
              <button type="button" class:on={settingsDesktop} onclick={() => { settingsDesktop = true; }}>Desktop</button>
            {/if}
            {#if !only}<button type="button" onclick={() => { focusArea('settings-modal'); }}>Focus</button>{/if}
          </div>
        </div>
        <div class="phone-frame" data-capture="settings-modal">
          <div class="phone-screen modal-scope">
            <SettingsModal
              settings={atlasSettings}
              syncNote="Synced to 3/3 hosts"
              desktop={settingsDesktop}
              onchange={(next) => { atlasSettings = next; mode = next.theme; }}
              onclose={noop}
            />
          </div>
        </div>
      </section>
    {/if}

    {#if visible('create-modal')}
      <section class="atlas-section" data-area="create-modal">
        <div class="atlas-sec-head">
          <h2>Create Terminal Modal</h2>
          {#if !only}<button type="button" onclick={() => { focusArea('create-modal'); }}>Focus</button>{/if}
        </div>
        <DesignLayouts section="create-modal" />
      </section>
    {/if}
  </main>
</div>

<style>
  :global(html),
  :global(body) {
    height: auto;
    overflow: visible;
    overscroll-behavior: auto;
  }
  :global(#app) {
    height: auto;
    min-height: 100dvh;
    overflow: visible;
    display: block;
  }
  .atlas-page {
    min-height: 100dvh;
    padding: 20px 24px 64px;
    background: var(--tone-13-8);
    color: var(--fg);
    font-family: var(--mono);
  }
  .atlas-page.solo {
    padding: 16px;
  }
  .atlas-page.capture {
    padding: 16px;
    display: flex;
    align-items: flex-start;
    justify-content: flex-start;
  }
  .atlas-page.capture .atlas-sec-head,
  .atlas-page.capture :global(.ws-controls) {
    display: none;
  }
  .atlas-topbar {
    position: sticky;
    top: 0;
    z-index: 60;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 0 14px;
    margin: -20px 0 24px;
    background: var(--tone-13-8-a92);
    backdrop-filter: blur(8px);
    border-bottom: 1px solid var(--line);
  }
  .atlas-title {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .atlas-title strong {
    font-size: 16px;
  }
  .atlas-title span {
    font-size: 11px;
    color: var(--dim);
  }
  .atlas-nav,
  .head-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .atlas-mode {
    display: inline-flex;
    gap: 2px;
    padding: 2px;
    border-radius: 8px;
    border: 1px solid var(--line);
  }
  .atlas-mode button {
    padding: 3px 8px;
    border-radius: 6px;
    color: var(--dim);
    font: 11px var(--mono);
    text-transform: capitalize;
  }
  .atlas-mode button.on {
    background: var(--surface);
    color: var(--fg);
  }
  .atlas-nav a,
  .atlas-sec-head button,
  .atlas-solo-bar button {
    padding: 5px 10px;
    border-radius: 6px;
    background: var(--surface);
    color: var(--fg-muted);
    font-size: 11px;
    text-decoration: none;
  }
  .atlas-nav a.atlas-home {
    background: var(--tone-26-40);
    color: var(--work);
  }
  .atlas-sec-head button.on {
    background: var(--tone-32-60);
    color: var(--fg);
  }
  .atlas-solo-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
    font-size: 12px;
    color: var(--dim);
  }
  .atlas-grid {
    display: flex;
    flex-wrap: wrap;
    gap: 28px;
    align-items: flex-start;
  }
  .atlas-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .atlas-section[data-area="terminal-recordings"] {
    min-width: 0;
    max-width: 100%;
  }
  .atlas-section.full {
    flex: 1 0 100%;
  }
  .atlas-sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .atlas-sec-head h2 {
    margin: 0;
    font-size: 13px;
    color: var(--fg-muted);
  }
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
  .phone-frame.tall,
  .phone-frame.kbd-frame {
    height: 500px;
  }
  .phone-screen {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .kbd-screen {
    background: var(--termbg);
  }
  .mock-term-area {
    flex: 1;
    padding: 14px 12px;
    font: 12px/1.5 var(--mono);
    color: var(--fg);
  }
  .mock-term-line.dim {
    color: var(--dim);
  }
  .mock-term-line.ok {
    color: var(--ind-work);
  }
  .atlas-vkb-dim :global(.vkb-cube-face),
  .atlas-vkb-dim :global(.vkb-key:not(.vkb-cube-key)) {
    opacity: 0.25;
  }
  .rel-scope,
  .modal-scope {
    position: relative;
    overflow: hidden;
  }
</style>
