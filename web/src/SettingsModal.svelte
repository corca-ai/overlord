<script lang="ts">
  import { disablePush, enablePush, getPushState, type PushState } from './push';
  import {
    activeTypography,
    DEFAULT_TYPOGRAPHY,
    patchTypography,
    type AppSettings,
    type TypographySettings,
  } from './settings';
  import { errorMessage } from './protocol';
  import { onEscapeCapture } from './dom-guards';
  import ExtensionsPanel from './ExtensionsPanel.svelte';
  import { discoverVoiceHosts, pickVoiceTargets, VOICE_LANGUAGES, type VoiceTarget } from './voice';
  import {
    clearSpeakerSamples,
    deleteSpeakerSample,
    enrollSpeakerSample,
    fetchSpeakerStatus,
    playSpeakerSample,
    recordPcmSample,
    renameSpeakerSample,
    type SamplePlayback,
    type SpeakerStatus,
  } from './voice-stream';

  interface HostEntry {
    name: string;
    url: string;
    online: boolean;
  }

  interface Props {
    settings: AppSettings;
    syncNote: string;
    hosts?: readonly HostEntry[];
    desktop?: boolean;
    onchange: (next: AppSettings) => void;
    onclose: () => void;
  }
  let { settings, syncNote, hosts = [], desktop = false, onchange, onclose }: Props = $props();

  let readyVoiceHosts = $state<string[]>([]);
  let voiceTargets = $state<VoiceTarget[]>([]);
  let speakerStatus = $state<SpeakerStatus | null>(null);
  let enrollBusy = $state(false);
  let enrollNote = $state('');
  let newSampleLabel = $state('');
  let playingId = $state<string | null>(null);
  let playback: SamplePlayback | null = null;
  let armedAction = $state<string | null>(null);
  let armTimer: ReturnType<typeof setTimeout> | undefined;

  function disarm(): void {
    clearTimeout(armTimer);
    armTimer = undefined;
    armedAction = null;
  }

  function armOrRun(key: string, action: () => void): void {
    if (armedAction === key) {
      disarm();
      action();
      return;
    }
    disarm();
    armedAction = key;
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

  let pushState = $state<PushState>('unsubscribed');
  let pushBusy = $state(false);
  let pushHint = $state('');

  $effect(() => {
    void getPushState().then((s) => {
      pushState = s;
    });
    void discoverVoiceHosts(hosts).then((list) => {
      readyVoiceHosts = list.filter((h) => h.voice).map((h) => h.name);
      const targets = pickVoiceTargets(list, settings.voiceHosts, 0);
      voiceTargets = targets;
      void fetchSpeakerStatus(targets).then((st) => {
        speakerStatus = st;
      });
    });
    return onEscapeCapture((e) => {
      e.preventDefault();
      e.stopPropagation();
      stopPlayback();
      disarm();
      onclose();
    });
  });

  function stopPlayback(): void {
    playback?.stop();
    playback = null;
    playingId = null;
  }

  function togglePlaySample(id: string): void {
    if (playingId === id) {
      stopPlayback();
      return;
    }
    stopPlayback();
    if (!speakerStatus) return;
    playingId = id;
    playback = playSpeakerSample(
      speakerStatus.url,
      id,
      () => {
        if (playingId === id) {
          playingId = null;
          playback = null;
        }
      },
      (msg) => {
        if (playingId === id) {
          playingId = null;
          playback = null;
          enrollNote = msg;
        }
      },
    );
  }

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
    onchange({ ...settings, mobileRail: !settings.mobileRail, updatedAt: Date.now() });
  }

  function patchVoice(patch: Partial<Pick<AppSettings, 'voiceHosts' | 'voiceLanguage' | 'voiceKeywords'>>): void {
    onchange({ ...settings, ...patch, updatedAt: Date.now() });
  }

  async function addVoiceSample(): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    stopPlayback();
    enrollBusy = true;
    enrollNote = 'Allow microphone…';
    try {
      const pcm = await recordPcmSample(5, (rem) => {
        enrollNote = rem > 0 ? `Speak now… ${rem}s` : 'Saving voiceprint…';
      });
      const res = await enrollSpeakerSample(voiceTargets, pcm, newSampleLabel);
      newSampleLabel = '';
      const sim = res.simAfter !== null ? ` · sim ${res.simAfter >= 0 ? '+' : ''}${res.simAfter.toFixed(2)}` : '';
      enrollNote = `Saved (${res.samples} samples${sim})`;
      speakerStatus = await fetchSpeakerStatus(voiceTargets);
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    } finally {
      enrollBusy = false;
    }
  }

  async function renameVoiceSample(id: string, label: string): Promise<void> {
    if (voiceTargets.length === 0) return;
    await renameSpeakerSample(voiceTargets, id, label);
    speakerStatus = await fetchSpeakerStatus(voiceTargets);
  }

  async function removeVoiceSample(id: string): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    if (playingId === id) stopPlayback();
    enrollBusy = true;
    try {
      await deleteSpeakerSample(voiceTargets, id);
      enrollNote = '';
      speakerStatus = await fetchSpeakerStatus(voiceTargets);
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    } finally {
      enrollBusy = false;
    }
  }

  async function clearVoiceSamples(): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    stopPlayback();
    enrollBusy = true;
    try {
      await clearSpeakerSamples(voiceTargets);
      enrollNote = 'Cleared';
      speakerStatus = await fetchSpeakerStatus(voiceTargets);
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    } finally {
      enrollBusy = false;
    }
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
  <div class="settings-dialog" role="dialog" aria-modal="true" aria-label="Settings" tabindex="-1" use:focusDialog>
    <header class="settings-head">
      <h2>Settings</h2>
      {#if desktop}<button type="button" class="settings-close" aria-label="Close" onclick={onclose}>✕</button>{/if}
    </header>

    <div class="settings-body">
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

      <div class="profile-tabs" role="tablist" aria-label="Device typography profile">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'mobile'}
          class:active={activeTab === 'mobile'}
          onclick={() => { selectedTab = 'mobile'; }}
        >
          Mobile{#if !desktop}<span class="profile-dot" aria-label="current device"></span>{/if}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'desktop'}
          class:active={activeTab === 'desktop'}
          onclick={() => { selectedTab = 'desktop'; }}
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

      <section class="voice-section" aria-label="Voice recognition">
        <div class="setting-info">
          <span class="setting-title">Voice (Qwen3-ASR)</span>
          <span class="setting-sub">
            {readyVoiceHosts.length > 0 ? `Ready: ${readyVoiceHosts.join(', ')}` : 'Swipe up from Space to dictate'}
          </span>
        </div>
        <label class="voice-field">
          <span class="setting-sub">Input language</span>
          <select
            class="voice-input"
            value={settings.voiceLanguage}
            onchange={(e) => { patchVoice({ voiceLanguage: e.currentTarget.value }); }}
          >
            {#each VOICE_LANGUAGES as lang (lang.value)}
              <option value={lang.value}>{lang.label}</option>
            {/each}
          </select>
        </label>
        <label class="voice-field">
          <span class="setting-sub">Voice hosts (blank = auto round-robin)</span>
          <input
            type="text"
            class="voice-input"
            value={settings.voiceHosts}
            placeholder="auto (e.g. host-a, host-b)"
            onchange={(e) => { patchVoice({ voiceHosts: e.currentTarget.value.trim() }); }}
          />
        </label>
        <label class="voice-field">
          <span class="setting-sub">Keywords (comma or newline separated)</span>
          <textarea
            class="voice-input voice-keywords"
            rows="7"
            value={settings.voiceKeywords}
            placeholder="overlord, agy, codex, tmux..."
            onchange={(e) => { patchVoice({ voiceKeywords: e.currentTarget.value.trim() }); }}
          ></textarea>
        </label>
        {#if speakerStatus?.available}
          <div class="voiceprint-box">
            <div class="setting-row">
              <div class="setting-info">
                <span class="setting-title">Voiceprint (optional)</span>
                <span class="setting-sub">
                  {enrollNote || (speakerStatus.enabled ? `Active · ${speakerStatus.samples} samples` : 'Off · recognizes any voice')}
                </span>
              </div>
              {#if speakerStatus.samples > 0}
                <button
                  type="button"
                  class="reset-btn"
                  class:danger-armed={armedAction === 'clear-samples'}
                  disabled={enrollBusy}
                  onclick={() => { armOrRun('clear-samples', () => { void clearVoiceSamples(); }); }}
                >{armedAction === 'clear-samples' ? 'Confirm clear?' : 'Clear all'}</button>
              {/if}
            </div>
            <div class="sample-add">
              <input
                type="text"
                class="voice-input"
                bind:value={newSampleLabel}
                disabled={enrollBusy}
                placeholder="Sample name (e.g. AirPods, MacBook)"
              />
              <button type="button" class="push-toggle" class:active={enrollBusy} disabled={enrollBusy} onclick={() => { void addVoiceSample(); }}>
                {enrollBusy ? 'Recording…' : '+ 5s'}
              </button>
            </div>
            {#if speakerStatus.items.length > 0}
              <div class="sample-list">
                {#each speakerStatus.items as item (item.id)}
                  <div class="sample-row">
                    <button
                      type="button"
                      class="sample-btn"
                      aria-label={playingId === item.id ? `Stop ${item.label || item.id}` : `Play ${item.label || item.id}`}
                      onclick={() => { togglePlaySample(item.id); }}
                    >
                      {playingId === item.id ? '■' : '▶'}
                    </button>
                    <input
                      type="text"
                      class="sample-label"
                      value={item.label}
                      placeholder={item.id}
                      aria-label={`Label for ${item.id}`}
                      onchange={(e) => { void renameVoiceSample(item.id, e.currentTarget.value); }}
                    />
                    <span class="sample-dur">{item.durationSec.toFixed(1)}s</span>
                    <button
                      type="button"
                      class="sample-btn del"
                      class:danger-armed={armedAction === `del:${item.id}`}
                      disabled={enrollBusy}
                      aria-label={`Delete ${item.label || item.id}`}
                      onclick={() => { armOrRun(`del:${item.id}`, () => { void removeVoiceSample(item.id); }); }}
                    >{armedAction === `del:${item.id}` ? 'Del?' : '✕'}</button>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </section>

      <ExtensionsPanel />
    </div>

    <footer class="settings-foot">
      <span class="sync-note">{syncNote || 'Synced across all hosts'}</span>
      <div class="foot-actions">
        <button
          type="button"
          class="reset-btn"
          class:danger-armed={armedAction === 'reset-fonts'}
          disabled={isDefault}
          onclick={() => { armOrRun('reset-fonts', resetFonts); }}
        >{armedAction === 'reset-fonts' ? 'Confirm reset?' : 'Reset'}</button>
        {#if !desktop}<button type="button" class="settings-close" aria-label="Close" onclick={onclose}>✕</button>{/if}
      </div>
    </footer>
  </div>
</div>

<style>
  .settings-backdrop { position:fixed; inset:0; z-index:200; display:flex; align-items:center; justify-content:center; padding:16px; background:oklch(0 0 0 / 0.55); }
  .settings-backdrop.mobile { padding:0; background:var(--bg); }
  .settings-dialog { width:100%; max-width:min(420px, 100%); max-height:calc(100dvh - 32px); display:flex; flex-direction:column; border:1px solid var(--line-strong); border-radius:12px; background:var(--bg); color:var(--fg); font-family:var(--mono); box-shadow:0 16px 40px oklch(0 0 0 / 0.55); overflow:hidden; }
  .settings-backdrop.mobile .settings-dialog { height:100%; max-width:none; max-height:none; border:0; border-radius:0; box-shadow:none; }
  .settings-head { flex:none; display:flex; align-items:center; justify-content:space-between; padding:12px 14px; border-bottom:1px solid var(--line); }
  .settings-backdrop.mobile .settings-head { padding:calc(var(--st) + 12px) calc(var(--sr) + 14px) 12px calc(var(--sl) + 14px); }
  .settings-head h2 { margin:0; font-family:var(--mono); font-weight:700; font-size:calc(14px * var(--ui-scale, 1)); line-height:1.2; color:var(--fg); }
  .settings-close { width:28px; height:28px; border-radius:6px; background:var(--surface); color:var(--fg); font-size:calc(13px * var(--ui-scale, 1)); display:flex; align-items:center; justify-content:center; }
  .settings-body { flex:1; min-height:0; display:flex; flex-direction:column; gap:14px; padding:14px; overflow-y:auto; }
  .settings-backdrop.mobile .settings-body { padding:14px calc(var(--sr) + 14px) 14px calc(var(--sl) + 14px); }
  .profile-tabs { display:grid; grid-template-columns:1fr 1fr; gap:4px; padding:3px; border-radius:8px; background:var(--termbg); border:1px solid var(--line); }
  .profile-tabs button { min-height:28px; border-radius:6px; background:transparent; color:var(--dim); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; justify-content:center; gap:6px; }
  .profile-tabs button.active { background:var(--surface); color:var(--fg); box-shadow:inset 0 0 0 1px var(--line-strong); }
  .profile-dot { width:5px; height:5px; border-radius:999px; background:var(--work); }
  .setting-row { display:flex; align-items:center; justify-content:space-between; gap:12px; }
  .setting-info { display:flex; flex-direction:column; gap:2px; min-width:0; }
  .setting-title { font-family:var(--mono); font-weight:600; font-size:calc(13px * var(--ui-scale, 1)); line-height:1.3; color:var(--fg); }
  .setting-sub { font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1.3; color:var(--dim); }
  .push-toggle { flex:none; min-height:32px; padding:0 11px; border-radius:7px; background:var(--surface); color:var(--fg-muted); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; gap:6px; }
  .push-toggle.active { background:oklch(0.32 0.06 250); color:var(--work); box-shadow:inset 0 0 0 1px oklch(0.70 0.16 250 / 0.45); }
  .stepper { flex:none; display:inline-flex; align-items:center; gap:4px; }
  .stepper button { width:32px; height:32px; border-radius:7px; background:var(--surface); color:var(--fg); font-family:var(--mono); font-weight:700; font-size:calc(15px * var(--ui-scale, 1)); line-height:1; display:flex; align-items:center; justify-content:center; }
  .stepper button:disabled { opacity:0.35; }
  .stepper-val { min-width:calc(46px * var(--ui-scale, 1)); text-align:center; font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; font-variant-numeric:tabular-nums; color:var(--fg); }
  .settings-foot { flex:none; display:flex; align-items:center; justify-content:space-between; gap:8px; padding:10px 14px; border-top:1px solid var(--line); background:var(--termbg); }
  .settings-backdrop.mobile .settings-foot { padding:8px calc(var(--sr) + 14px) max(8px, var(--sb)) calc(var(--sl) + 14px); }
  .foot-actions { flex:none; display:flex; align-items:center; gap:8px; }
  .sync-note { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1.2; color:var(--dim); }
  .reset-btn { flex:none; min-height:28px; padding:0 10px; border-radius:6px; background:var(--surface); color:var(--fg-muted); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1; }
  .reset-btn:disabled { opacity:0.35; }
  .voice-section { display:flex; flex-direction:column; gap:10px; padding-top:10px; border-top:1px solid var(--line); }
  .voice-field { display:flex; flex-direction:column; gap:4px; }
  .voice-input { width:100%; padding:7px 9px; border:1px solid var(--line); border-radius:7px; background:var(--surface); color:var(--fg); font-family:var(--mono); font-size:calc(12px * var(--ui-scale, 1)); box-sizing:border-box; }
  .voice-input:focus { outline:none; border-color:oklch(0.62 0.14 250); }
  .voice-keywords { resize:vertical; min-height:140px; line-height:1.45; }
  .voiceprint-box { display:flex; flex-direction:column; gap:8px; padding-top:8px; border-top:1px solid var(--line); }
  .sample-add { display:flex; align-items:center; gap:6px; }
  .sample-list { display:flex; flex-direction:column; gap:4px; max-height:160px; overflow-y:auto; }
  .sample-row { display:flex; align-items:center; gap:6px; padding:4px 6px; border-radius:7px; background:var(--surface); }
  .sample-btn { flex:none; width:24px; height:24px; border-radius:5px; background:var(--termbg); color:var(--fg); font-size:11px; display:flex; align-items:center; justify-content:center; }
  .sample-btn.del { color:var(--dim); }
  .sample-btn.del.danger-armed { width:auto; padding:0 6px; }
  .danger-armed { background:oklch(0.52 0.19 25); color:oklch(0.98 0 0); }
  .sample-btn:disabled { opacity:0.35; }
  .sample-label { flex:1; min-width:0; padding:2px 4px; border:0; border-radius:4px; background:transparent; color:var(--fg); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); }
  .sample-label:focus { outline:none; background:var(--termbg); }
  .sample-dur { flex:none; font-size:calc(10px * var(--ui-scale, 1)); color:var(--dim); font-variant-numeric:tabular-nums; }
</style>
