<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { onDestroy } from 'svelte';
  import { disablePush, enablePush, getPushState, type PushState } from './push';
  import {
    activeTypography,
    DEFAULT_TYPOGRAPHY,
    patchTypography,
    type AppSettings,
    type TypographySettings,
    nextStamp,
  } from './settings';
  import { TERMINAL_CHOICES, THEME_CHOICES, type TerminalChoice, type ThemeChoice } from './theme';
  import { errorMessage } from './protocol';
  import { onEscapeCapture, prefersReducedMotion } from './dom-guards';
  import ExtensionsPanel from './ExtensionsPanel.svelte';
  import VoiceSettings from './VoiceSettings.svelte';

  interface HostEntry {
    name: string;
    url: string;
    online: boolean;
  }

  interface Props {
    settings: AppSettings;
    /** The choice in force when the dialog opened. */
    theme?: ThemeChoice;
    onthemechange?: (next: ThemeChoice) => void;
    terminal?: TerminalChoice;
    onterminalchange?: (next: TerminalChoice) => void;
    syncNote: string;
    hosts?: readonly HostEntry[];
    desktop?: boolean;
    onchange: (next: AppSettings) => void;
    onclose: () => void;
  }
  let { settings, theme = 'system', onthemechange, terminal = 'dark', onterminalchange, syncNote, hosts = [], desktop = false, onchange, onclose }: Props = $props();

  type SectionId = 'general' | 'voice' | 'extensions';
  const SECTIONS: readonly { id: SectionId; label: string }[] = [
    { id: 'general', label: 'General' },
    { id: 'voice', label: 'Voice' },
    { id: 'extensions', label: 'Extensions' },
  ];
  let activeSection = $state<SectionId>('general');
  let bodyEl = $state<HTMLDivElement>();
  let generalEl = $state<HTMLDivElement>();
  let voiceEl = $state<HTMLDivElement>();
  let extensionsEl = $state<HTMLDivElement>();

  /** One that was chosen counts as the one in view, though the end of the page keeps it lower. */
  let chosen = false;

  function scrollToSection(id: SectionId): void {
    chosen = true;
    activeSection = id;
    const target = id === 'general' ? generalEl : id === 'voice' ? voiceEl : extensionsEl;
    target?.scrollIntoView({ behavior: prefersReducedMotion() ? 'auto' : 'smooth', block: 'start' });
  }

  function syncActiveSection(): void {
    if (!desktop || !bodyEl || chosen) return;
    const top = bodyEl.getBoundingClientRect().top + 36;
    if (extensionsEl && extensionsEl.getBoundingClientRect().top <= top) activeSection = 'extensions';
    else if (voiceEl && voiceEl.getBoundingClientRect().top <= top) activeSection = 'voice';
    else activeSection = 'general';
  }

  let armedReset = $state(false);
  let armTimer: ReturnType<typeof setTimeout> | undefined;
  function disarm(): void {
    clearTimeout(armTimer);
    armTimer = undefined;
    armedReset = false;
  }
  function armOrReset(): void {
    if (armedReset) {
      disarm();
      resetFonts();
      return;
    }
    disarm();
    armedReset = true;
    armTimer = setTimeout(disarm, 3500);
  }

  let selectedTab = $state<'mobile' | 'desktop' | null>(null);
  const activeTab = $derived(selectedTab ?? (desktop ? 'desktop' : 'mobile'));
  const editingDesktop = $derived(activeTab === 'desktop');
  const cur = $derived(activeTypography(settings, editingDesktop));
  const isDefault = $derived(
    cur.uiScale === DEFAULT_TYPOGRAPHY.uiScale &&
      cur.termFontSize === DEFAULT_TYPOGRAPHY.termFontSize &&
      cur.termLineHeight === DEFAULT_TYPOGRAPHY.termLineHeight &&
      cur.editorFontSize === DEFAULT_TYPOGRAPHY.editorFontSize &&
      cur.editorLineHeight === DEFAULT_TYPOGRAPHY.editorLineHeight &&
      (editingDesktop || settings.mobileRail),
  );

  let pickedTheme = $state<ThemeChoice | null>(null);
  const currentTheme = $derived(pickedTheme ?? theme);
  function pickTheme(next: ThemeChoice): void {
    pickedTheme = next;
    onthemechange?.(next);
  }

  let pickedTerminal = $state<TerminalChoice | null>(null);
  const currentTerminal = $derived(pickedTerminal ?? terminal);
  function pickTerminal(next: TerminalChoice): void {
    pickedTerminal = next;
    onterminalchange?.(next);
  }

  let pushState = $state<PushState>('unsubscribed');
  let pushBusy = $state(false);
  let pushHint = $state('');

  $effect(() => {
    void getPushState().then((s) => {
      pushState = s;
    });
    return onEscapeCapture((e) => {
      e.preventDefault();
      e.stopPropagation();
      disarm();
      onclose();
    });
  });

  onDestroy(disarm);

  async function togglePush(): Promise<void> {
    if (pushBusy) return;
    if (pushState === 'unsupported') {
      pushHint = 'Add to Home Screen for push';
      return;
    }
    if (pushState === 'denied') {
      pushHint = 'Enable notifications in Settings';
      return;
    }
    pushBusy = true;
    pushHint = '';
    try {
      pushState = pushState === 'subscribed' ? await disablePush() : await enablePush();
    } catch (e: unknown) {
      pushHint = errorMessage(e);
    } finally {
      pushBusy = false;
    }
  }

  interface StepperSpec {
    key: keyof TypographySettings;
    title: string;
    sub: string;
    label: string;
    min: number;
    max: number;
    step: number;
    precision: number;
    format: (v: number) => string;
  }

  const STEPPERS: readonly StepperSpec[] = [
    {
      key: 'uiScale',
      title: 'UI font size',
      sub: 'All UI text (except keyboard)',
      label: 'UI font size',
      min: 0.85,
      max: 1.35,
      step: 0.05,
      precision: 100,
      format: (v) => `${Math.round(v * 100)}%`,
    },
    {
      key: 'termFontSize',
      title: 'Terminal font size',
      sub: 'Live terminal canvas & IME',
      label: 'terminal font size',
      min: 9,
      max: 22,
      step: 1,
      precision: 1,
      format: (v) => `${v}px`,
    },
    {
      key: 'termLineHeight',
      title: 'Terminal line height',
      sub: 'Vertical spacing between rows',
      label: 'terminal line height',
      min: 1,
      max: 1.8,
      step: 0.1,
      precision: 10,
      format: (v) => `${v.toFixed(1)}×`,
    },
    {
      key: 'editorFontSize',
      title: 'Editor font size',
      sub: 'Code & text file editor',
      label: 'editor font size',
      min: 9,
      max: 22,
      step: 1,
      precision: 1,
      format: (v) => `${v}px`,
    },
    {
      key: 'editorLineHeight',
      title: 'Editor line height',
      sub: 'Vertical spacing in editor',
      label: 'editor line height',
      min: 1,
      max: 2,
      step: 0.1,
      precision: 10,
      format: (v) => `${v.toFixed(1)}×`,
    },
  ];

  function stepTypography(spec: StepperSpec, dir: -1 | 1): void {
    const clamped = Math.max(spec.min, Math.min(spec.max, cur[spec.key] + spec.step * dir));
    const value = Math.round(clamped * spec.precision) / spec.precision;
    onchange(patchTypography(settings, editingDesktop, { [spec.key]: value }));
  }

  function toggleMobileRail(): void {
    onchange({ ...settings, mobileRail: !settings.mobileRail, updatedAt: nextStamp(settings) });
  }

  function resetFonts(): void {
    const next = patchTypography(settings, editingDesktop, { ...DEFAULT_TYPOGRAPHY });
    onchange(editingDesktop ? next : { ...next, mobileRail: true });
  }

  function pushLabel(state: PushState): string {
    if (state === 'subscribed') return 'On';
    if (state === 'denied') return 'Blocked';
    if (state === 'unsupported') return 'Unavailable';
    return 'Off';
  }

  function focusDialog(node: HTMLElement): void {
    node.focus({ preventScroll: true });
  }
</script>

<div class="settings-backdrop" class:mobile={!desktop} role="presentation" onclick={(e) => { if (e.target === e.currentTarget) onclose(); }}>
  <div class="settings-dialog" class:desktop role="dialog" aria-modal="true" aria-label="Settings" tabindex="-1" use:focusDialog>
    <header class="settings-head">
      <h2>Settings</h2>
      {#if desktop}<button type="button" class="settings-close" aria-label="Close" onclick={onclose}><CloseIcon /></button>{/if}
    </header>

    <div class="settings-main" class:desktop>
      {#if desktop}
        <nav class="settings-toc" aria-label="Settings sections">
          {#each SECTIONS as sec (sec.id)}
            <button
              type="button"
              class="toc-item"
              class:active={activeSection === sec.id}
              aria-current={activeSection === sec.id ? 'page' : undefined}
              onclick={() => { scrollToSection(sec.id); }}
            >{sec.label}</button>
          {/each}
        </nav>
      {/if}

      <div class="settings-body" bind:this={bodyEl} onscroll={syncActiveSection} onwheel={() => { chosen = false; }} onpointerdown={() => { chosen = false; }} onkeydown={() => { chosen = false; }} role="presentation">
        <div class="settings-section" bind:this={generalEl}>
          <div class="setting-row">
            <div class="setting-info">
              <span class="setting-title">Push notifications</span>
              <span class="setting-sub">{pushHint || (pushState === 'unsupported' ? 'Add to Home Screen for push' : 'Alert on needs_you & task completion')}</span>
            </div>
            <button
              type="button"
              class="push-toggle"
              class:active={pushState === 'subscribed'}
              disabled={pushBusy}
              aria-label="Push notifications"
              aria-pressed={pushState === 'subscribed'}
              onclick={() => { void togglePush(); }}
            >
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/>
                <path d="M13.73 21a2 2 0 0 1-3.46 0"/>
              </svg>
              <span>{pushLabel(pushState)}</span>
            </button>
          </div>

          <div class="setting-row">
            <div class="setting-info">
              <span class="setting-title">Appearance</span>
              <span class="setting-sub">This device only</span>
            </div>
            <div class="profile-tabs theme-tabs" role="radiogroup" aria-label="Appearance">
              {#each THEME_CHOICES as choice (choice)}
                <button type="button" role="radio" aria-checked={currentTheme === choice} class:active={currentTheme === choice} onclick={() => { pickTheme(choice); }}>{choice}</button>
              {/each}
            </div>
          </div>

          <div class="setting-row">
            <div class="setting-info">
              <span class="setting-title">Terminal in light mode</span>
              <span class="setting-sub">This device only</span>
            </div>
            <div class="profile-tabs theme-tabs" role="radiogroup" aria-label="Terminal in light mode">
              {#each TERMINAL_CHOICES as choice (choice)}
                <button type="button" role="radio" aria-checked={currentTerminal === choice} class:active={currentTerminal === choice} onclick={() => { pickTerminal(choice); }}>{choice}</button>
              {/each}
            </div>
          </div>

          <div class="profile-tabs" role="tablist" aria-label="Device typography profile">
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'mobile'}
              class:active={activeTab === 'mobile'}
              onclick={() => { disarm(); selectedTab = 'mobile'; }}
            >
              Mobile{#if !desktop}<span class="profile-dot" aria-label="current device"></span>{/if}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'desktop'}
              class:active={activeTab === 'desktop'}
              onclick={() => { disarm(); selectedTab = 'desktop'; }}
            >
              Desktop{#if desktop}<span class="profile-dot" aria-label="current device"></span>{/if}
            </button>
          </div>

          {#if !editingDesktop}
            <div class="setting-row">
              <div class="setting-info">
                <span class="setting-title">Session rail</span>
                <span class="setting-sub">Always show icon rail beside terminal</span>
              </div>
              <button
                type="button"
                class="push-toggle"
                class:active={settings.mobileRail}
                aria-label="Session rail"
                aria-pressed={settings.mobileRail}
                onclick={toggleMobileRail}
              >
                <span>{settings.mobileRail ? 'On' : 'Off'}</span>
              </button>
            </div>
          {/if}

          {#each STEPPERS as spec (spec.key)}
            {@const value = cur[spec.key]}
            <div class="setting-row">
              <div class="setting-info">
                <span class="setting-title">{spec.title}</span>
                <span class="setting-sub">{spec.sub}</span>
              </div>
              <div class="stepper">
                <button type="button" aria-label={`Decrease ${spec.label}`} disabled={value <= spec.min} onclick={() => { stepTypography(spec, -1); }}>−</button>
                <span class="stepper-val">{spec.format(value)}</span>
                <button type="button" aria-label={`Increase ${spec.label}`} disabled={value >= spec.max} onclick={() => { stepTypography(spec, 1); }}>+</button>
              </div>
            </div>
          {/each}
        </div>

        <div class="settings-section" bind:this={voiceEl}>
          <VoiceSettings {settings} {hosts} {onchange} />
        </div>

        <div class="settings-section" bind:this={extensionsEl}>
          <ExtensionsPanel />
        </div>
      </div>
    </div>

    <footer class="settings-foot">
      <button
        type="button"
        class="reset-btn"
        class:danger-armed={armedReset}
        disabled={isDefault}
        onclick={armOrReset}
      >{armedReset ? 'Confirm reset?' : 'Reset'}</button>
      <span class="sync-note">{syncNote || 'Synced across all hosts'}</span>
      {#if !desktop}<button type="button" class="settings-close" aria-label="Close" onclick={onclose}><CloseIcon /></button>{/if}
    </footer>
  </div>
</div>

<style>
  .settings-backdrop { position:fixed; inset:0; z-index:200; display:flex; align-items:center; justify-content:center; padding:16px; background:var(--scrim); }
  .settings-backdrop.mobile { padding:0; background:var(--bg); }
  .settings-dialog { width:100%; max-width:min(420px, 100%); max-height:calc(100dvh - 32px); display:flex; flex-direction:column; border:1px solid var(--line-strong); border-radius:var(--r-panel); background:var(--bg); color:var(--fg); font-family:var(--mono); box-shadow:0 16px 40px var(--shadow); overflow:hidden; }
  /* Beside Overlord's keyboard, the dialog takes the room that is left. */
  :global(.field-typing) .settings-backdrop { position:absolute; }
  :global(.field-typing) .settings-dialog.desktop { height:min(620px, 100%); max-height:100%; }
  .settings-dialog.desktop { max-width:min(760px, calc(100vw - 48px)); height:min(620px, calc(100dvh - 48px)); max-height:calc(100dvh - 48px); }
  .settings-backdrop.mobile .settings-dialog { height:100%; max-width:none; max-height:none; border:0; border-radius:0; box-shadow:none; }
  .settings-head { flex:none; display:flex; align-items:center; justify-content:space-between; padding:12px 14px; border-bottom:1px solid var(--line); }
  .settings-backdrop.mobile .settings-head { padding:calc(var(--st) + 12px) calc(var(--sr) + 14px) 12px calc(var(--sl) + 14px); }
  .settings-head h2 { margin:0; font-family:var(--mono); font-weight:700; font-size:calc(14px * var(--ui-scale, 1)); line-height:1.2; color:var(--fg); }
  .settings-close { width:28px; height:28px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg); font-size:calc(13px * var(--ui-scale, 1)); display:flex; align-items:center; justify-content:center; }
  .settings-main { flex:1; min-height:0; display:flex; flex-direction:column; }
  .settings-main.desktop { flex-direction:row; }
  .settings-toc { flex:none; width:168px; display:flex; flex-direction:column; gap:4px; padding:12px 10px; border-right:1px solid var(--line); background:var(--ground); }
  .toc-item { width:100%; padding:8px 10px; border-radius:var(--r-control); background:transparent; color:var(--dim); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); text-align:left; }
  .toc-item:hover { color:var(--fg); background:var(--surface); }
  .toc-item.active { background:var(--surface); color:var(--fg); box-shadow:inset 0 0 0 1px var(--line-strong); }
  .settings-body { flex:1; min-height:0; display:flex; flex-direction:column; gap:18px; padding:14px; overflow-y:auto; }
  .settings-section { display:flex; flex-direction:column; gap:14px; scroll-margin-top:14px; }
  .settings-main.desktop .settings-body { padding:18px 20px; }
  .settings-backdrop.mobile .settings-body { padding:14px calc(var(--sr) + 14px) 14px calc(var(--sl) + 14px); }
  .profile-tabs { display:grid; grid-template-columns:1fr 1fr; gap:4px; padding:3px; border-radius:var(--r-panel); background:var(--sunken); border:1px solid var(--line); }
  .theme-tabs { flex:none; grid-template-columns:none; grid-auto-flow:column; }
  .theme-tabs button { padding:0 9px; text-transform:capitalize; }
  .profile-tabs button { min-height:28px; border-radius:var(--r-control); background:transparent; color:var(--dim); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; justify-content:center; gap:6px; }
  .profile-tabs button.active { background:var(--surface); color:var(--fg); box-shadow:inset 0 0 0 1px var(--line-strong); }
  .profile-dot { width:5px; height:5px; border-radius:var(--r-pill); background:var(--work); }
  .setting-row { display:flex; align-items:center; justify-content:space-between; gap:12px; }
  .setting-info { display:flex; flex-direction:column; gap:2px; min-width:0; }
  .setting-title { font-family:var(--mono); font-weight:600; font-size:calc(13px * var(--ui-scale, 1)); line-height:1.3; color:var(--fg); }
  .setting-sub { font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1.3; color:var(--dim); }
  .push-toggle { flex:none; min-height:32px; padding:0 11px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; gap:6px; }
  .push-toggle.active { background:var(--accent-bg); color:var(--work); box-shadow:inset 0 0 0 1px oklch(from var(--work) l c h / 0.45); }
  .stepper { flex:none; display:inline-flex; align-items:center; gap:4px; }
  .stepper button { width:32px; height:32px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg); font-family:var(--mono); font-weight:700; font-size:calc(15px * var(--ui-scale, 1)); line-height:1; display:flex; align-items:center; justify-content:center; }
  .stepper button:disabled { opacity:0.35; }
  .stepper-val { min-width:calc(46px * var(--ui-scale, 1)); text-align:center; font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; font-variant-numeric:tabular-nums; color:var(--fg); }
  .settings-foot { flex:none; display:flex; align-items:center; justify-content:space-between; gap:8px; padding:10px 14px; border-top:1px solid var(--line); background:var(--ground); }
  .settings-backdrop.mobile .settings-foot { padding:8px calc(var(--sr) + 14px) max(8px, var(--sb)) calc(var(--sl) + 14px); }
  .sync-note { flex:1; min-width:0; text-align:center; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1.2; color:var(--dim); }
  .reset-btn { flex:none; min-height:28px; padding:0 10px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1; }
  .reset-btn:disabled { opacity:0.35; }
  .danger-armed { background:var(--err-strong); color:var(--on-solid); }
</style>
