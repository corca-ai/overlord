<script lang="ts">
  import { onMount } from 'svelte';
  import DesignFigure from './DesignFigure.svelte';
  import DesignLayouts from './DesignLayouts.svelte';
  import DesignTokens from './DesignTokens.svelte';
  import PaneTree from './PaneTree.svelte';
  import Preview from './Preview.svelte';
  import QuotaBar from './QuotaBar.svelte';
  import SettingsModal from './SettingsModal.svelte';
  import MachineStats from './MachineStats.svelte';
  import VirtualKeyboard from './VirtualKeyboard.svelte';
  import VkbArcMenu from './VkbArcMenu.svelte';
  import {
    ATLAS_ARC_GEO,
    ATLAS_ARC_LEFT_GEO,
    ATLAS_CODE_SHOWN,
    ATLAS_HTML_SHOWN,
    ATLAS_MARKDOWN_SHOWN,
    ATLAS_METRICS,
    ATLAS_NOW,
    ATLAS_PEERS,
    ATLAS_QUOTAS,
    ATLAS_ROWS,
    ATLAS_SETTINGS,
  } from './design-fixtures';
  import { CHAPTERS } from './design-manifest';

  const params = new URLSearchParams(location.search);
  let only = $state(params.get('only') ?? '');
  type Theme = 'dark' | 'light';
  const initialTheme: Theme = params.get('theme') === 'light' ? 'light' : 'dark';
  document.documentElement.dataset['theme'] = initialTheme;
  let theme = $state<Theme>(initialTheme);
  const captureMode = params.get('capture') === '1';
  let atlasSettings = $state({ ...ATLAS_SETTINGS });
  let arcHand = $state<'right' | 'left'>('right');
  let arcIndex = $state(1);
  let arcCancelled = $state(false);
  const visible = (id: string): boolean => !only || only === id;

  function syncUrl(): void {
    const query = new URLSearchParams();
    if (only) query.set('only', only);
    if (theme === 'light') query.set('theme', theme);
    history.replaceState({}, '', query.size > 0 ? `?${query}` : location.pathname);
  }

  function toggleTheme(): void {
    theme = theme === 'dark' ? 'light' : 'dark';
    document.documentElement.dataset['theme'] = theme;
    syncUrl();
  }

  function focusArea(id: string): void {
    only = id;
    syncUrl();
    if (id) window.scrollTo(0, 0);
  }

  // Dialog specimens grab focus on open, which would scroll the page down to them.
  // Keep the page inert until the browser has processed autofocus for the first frame.
  let settled = $state(false);
  onMount(() => {
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        settled = true;
        document.getElementById(location.hash.slice(1))?.scrollIntoView();
      }),
    );
  });

  const noop = (): void => {};
  const noopMove = (): Promise<boolean> => Promise.resolve(false);
</script>

{#snippet themeToggle()}
  <button type="button" class="theme-switch" role="switch" aria-label="Light theme" aria-checked={theme === 'light'} onclick={toggleTheme}>
    <span class:current={theme === 'dark'}>Dark</span>
    <i class="track"></i>
    <span class:current={theme === 'light'}>Light</span>
  </button>
{/snippet}

{#snippet arcControls()}
  <button type="button" class="atlas-btn on" onclick={() => { arcHand = arcHand === 'right' ? 'left' : 'right'; }}>{arcHand === 'right' ? 'Right thumb' : 'Left thumb'}</button>
  <button type="button" class="atlas-btn" onclick={() => { arcIndex = (arcIndex + 1) % 3; }}>Item {arcIndex + 1}/3</button>
  <button type="button" class="atlas-btn" class:on={arcCancelled} aria-pressed={arcCancelled} onclick={() => { arcCancelled = !arcCancelled; }}>Cancel</button>
{/snippet}

{#snippet specimen(id: string)}
  {#if id === 'dashboard-mobile'}
    <div class="atlas-frame phone" data-capture="dashboard-mobile">
      <div class="atlas-stage">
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
              <MachineStats now={ATLAS_NOW} metrics={ATLAS_METRICS[peer.name] ?? null} stale={peer.name === 'mac-mini'} />
            {/snippet}
            {#snippet machineStatus(peer)}
              {#if peer.name === 'mac-mini'}<span>offline</span>{/if}
            {/snippet}
          </PaneTree>
        </div>
      </div>
    </div>
  {:else if id === 'keyboard-arc'}
    <div class="atlas-frame phone" data-capture="keyboard-arc">
      <div class="atlas-stage term">
        <div class="mock-term-area" data-theme="dark">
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
  {:else if id === 'html-preview'}
    <div class="atlas-frame phone" data-capture="html-preview">
      <div class="atlas-stage">
        <Preview shown={ATLAS_HTML_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={true} onclose={noop} />
      </div>
    </div>
  {:else if id === 'markdown-preview'}
    <div class="atlas-frame phone" data-capture="markdown-preview">
      <div class="atlas-stage">
        <Preview shown={ATLAS_MARKDOWN_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={true} onclose={noop} />
      </div>
    </div>
  {:else if id === 'code-editor'}
    <div class="atlas-frame phone" data-capture="code-editor">
      <div class="atlas-stage">
        <Preview shown={ATLAS_CODE_SHOWN} cwd="/Users/dev/projects/overlord" initialPreview={false} onclose={noop} />
      </div>
    </div>
  {:else if id === 'settings-modal'}
    <div class="atlas-frame phone" data-capture="settings-modal">
      <div class="atlas-stage">
        <SettingsModal
          settings={atlasSettings}
          syncNote="Synced to 3/3 hosts"
          desktop={false}
          onchange={(next) => { atlasSettings = next; }}
          onclose={noop}
        />
      </div>
    </div>
  {:else if id === 'settings-desktop'}
    <div class="atlas-frame wide" data-capture="settings-desktop">
      <div class="atlas-stage">
        <SettingsModal
          settings={atlasSettings}
          syncNote="Synced to 3/3 hosts"
          desktop={true}
          onchange={(next) => { atlasSettings = next; }}
          onclose={noop}
        />
      </div>
    </div>
  {:else if id === 'create-modal'}
    <DesignLayouts section="create-modal" />
  {/if}
{/snippet}

<div class="atlas-page" class:solo={Boolean(only)} class:capture={captureMode}>
  {#if !only}
    <nav class="atlas-index" aria-label="Atlas chapters">
      <a class="home" href="/">← App</a>
      {@render themeToggle()}
      <ol>
        {#each CHAPTERS as chapter, c (chapter.id)}
          <li>
            <a href={`#${chapter.id}`}><span class="atlas-num">{c + 1}</span>{chapter.title}</a>
            {#if chapter.areas.length > 1}
              <ol>
                {#each chapter.areas as area (area.id)}<li><a href={`#${area.id}`}>{area.label}</a></li>{/each}
              </ol>
            {/if}
          </li>
        {/each}
      </ol>
    </nav>
  {:else if !captureMode}
    <div class="atlas-solo-bar">
      <button type="button" class="atlas-btn on" onclick={() => { focusArea(''); }}>← All areas</button>
      {@render themeToggle()}
    </div>
  {/if}

  <main inert={!settled}>
    {#if !only}
      <header class="atlas-grid atlas-masthead">
        <h1>Design Atlas</h1>
        <p class="atlas-note">Overlord’s production components, rendered live with inert fixtures.</p>
      </header>
    {/if}
    {#each CHAPTERS as chapter, c (chapter.id)}
      {#if chapter.areas.some((area) => visible(area.id))}
        <section id={chapter.id} class="atlas-chapter">
          {#if !only}
            <header class="atlas-grid atlas-head">
              <div class="atlas-title">
                <h2><span class="atlas-num">{c + 1}</span>{chapter.title}</h2>
                {#if chapter.section}
                  <button type="button" class="atlas-btn" aria-label={`Focus ${chapter.title}`} onclick={() => { focusArea(chapter.areas[0]!.id); }}>Focus</button>
                {/if}
              </div>
              <p class="atlas-note">{chapter.note}</p>
            </header>
          {/if}
          {#if chapter.section === 'desktop-workspace'}
            <DesignLayouts section="desktop-workspace" />
          {:else if chapter.section}
            <DesignTokens section={chapter.section} {theme} />
          {:else}
            <div class="atlas-grid">
              {#each chapter.areas as area, a (area.id)}
                {#if visible(area.id)}
                  <DesignFigure
                    id={area.id}
                    num={`${c + 1}.${a + 1}`}
                    title={area.label}
                    note={area.note ?? ''}
                    span={only && area.span ? 'full' : (area.span ?? 'module')}
                    onfocus={only ? undefined : () => { focusArea(area.id); }}
                    controls={area.id === 'keyboard-arc' ? arcControls : undefined}
                  >
                    {@render specimen(area.id)}
                  </DesignFigure>
                {/if}
              {/each}
            </div>
          {/if}
        </section>
      {/if}
    {/each}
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
    padding: 0 var(--margin) 128px;
    background: var(--ground);
    color: var(--fg);
    font-family: var(--mono);
  }
  main {
    width: var(--content);
    margin-inline: auto;
  }

  /* Index: a one-line bar by default, a margin column once three units fit beside the content. */
  .atlas-index {
    position: sticky;
    top: 0;
    z-index: 300;
    display: flex;
    align-items: center;
    gap: var(--gutter);
    height: var(--bar-h);
    margin-inline: calc(-1 * var(--margin));
    padding-inline: calc((100% - var(--content)) / 2 + var(--margin));
    overflow-x: auto;
    scrollbar-width: none;
    background: var(--ground);
    border-bottom: 1px solid var(--line);
    font-size: 12px;
    line-height: 24px;
    white-space: nowrap;
  }
  .atlas-index a {
    color: var(--fg-muted);
    text-decoration: none;
  }
  .atlas-index a:hover {
    color: var(--fg);
    text-decoration: underline;
    text-underline-offset: 4px;
  }
  .atlas-index ol {
    display: flex;
    gap: var(--gutter);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .atlas-index .atlas-num {
    width: 2ch;
  }
  .atlas-index ol ol {
    display: none;
  }
  @media (min-width: 1489px) {
    .atlas-page:not(.solo) {
      --bar-h: 0px;
      display: grid;
      grid-template-columns: calc(3 * var(--unit) + 2 * var(--gutter)) var(--content);
      column-gap: var(--gutter);
      justify-content: center;
    }
    .atlas-index {
      top: 0;
      align-self: start;
      flex-direction: column;
      align-items: flex-start;
      height: auto;
      max-height: 100dvh;
      margin: 0;
      padding: 72px 0 32px;
      overflow: hidden auto;
      background: none;
      border: 0;
    }
    .atlas-index ol {
      flex-direction: column;
      gap: 8px;
    }
    .atlas-index ol ol {
      display: flex;
      gap: 0;
      padding-left: 2ch;
    }
    .atlas-index ol ol a {
      color: var(--dim);
    }
  }

  .atlas-masthead {
    align-items: last baseline;
    padding-top: 64px;
  }
  h1 {
    font-size: 56px;
    line-height: 64px;
    letter-spacing: -0.02em;
  }
  .atlas-chapter {
    padding-top: 96px;
    scroll-margin-top: calc(var(--bar-h) - 48px);
  }
  .atlas-head {
    row-gap: 8px;
    align-items: start;
    margin-bottom: 40px;
  }
  .atlas-head h2 {
    font-size: 24px;
    line-height: 32px;
  }
  .atlas-head h2 .atlas-num {
    width: 2ch;
  }
  .atlas-head .atlas-note {
    padding-top: 4px;
  }
  .atlas-title {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .theme-switch {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    color: var(--dim);
    font-size: 11px;
    white-space: nowrap;
  }
  .theme-switch .current {
    color: var(--fg);
  }
  .theme-switch:focus-visible {
    outline: 2px solid var(--work);
    outline-offset: 3px;
    border-radius: var(--r-mark);
  }
  /* Neither theme is "off", so the track stays neutral and only the thumb moves. */
  .track {
    width: 28px;
    height: 16px;
    padding: 2px;
    border-radius: var(--r-panel);
    background: var(--line-strong);
  }
  .track::before {
    content: '';
    display: block;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--fg);
    transition: transform var(--state) ease;
  }
  [aria-checked='true'] .track::before {
    transform: translateX(12px);
  }

  .atlas-title .atlas-btn {
    margin-right: -8px;
  }

  .solo .atlas-chapter {
    padding-top: 0;
  }
  .atlas-solo-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    width: var(--content);
    height: 72px;
    margin-inline: auto;
  }
  .capture {
    padding: 16px;
  }
  .capture main {
    margin: 0;
  }
  .capture :global(.atlas-caption) {
    display: none;
  }

  .atlas-list-scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 6px 0;
  }
  .atlas-stage.term {
    background: var(--ground);
  }
  .mock-term-area {
    flex: 1;
    background: var(--ground);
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
  /* The dialog sizes itself to the viewport; here the frame is its viewport. */
  .atlas-stage :global(.settings-dialog.desktop) {
    height: 100%;
    max-height: none;
    max-width: 760px;
  }
</style>
