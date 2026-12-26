<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { onDestroy, untrack } from 'svelte';
  import { errorMessage } from './protocol';
  import { nextStamp, type AppSettings } from './settings';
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
  } from './speaker';

  interface HostEntry {
    name: string;
    url: string;
    online: boolean;
  }

  interface Props {
    settings: AppSettings;
    hosts: readonly HostEntry[];
    onchange: (next: AppSettings) => void;
  }

  let { settings, hosts, onchange }: Props = $props();

  let readyVoiceHosts = $state<string[]>([]);
  let voiceTargets = $state<VoiceTarget[]>([]);
  let speakerStatus = $state<SpeakerStatus | null>(null);
  let enrollBusy = $state(false);
  let enrollNote = $state('');
  /** What is being typed, which settings from another device do not replace. */
  let typing = $state<{ voiceHosts?: string; voiceKeywords?: string }>({});
  /** Takes what was typed. The page's own keyboard makes no `change` event before the field is left. */
  function commit(setting: 'voiceHosts' | 'voiceKeywords'): void {
    const value = typing[setting]?.trim();
    delete typing[setting];
    if (value !== undefined && value !== settings[setting]) patchVoice({ [setting]: value });
  }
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

  function stopPlayback(): void {
    playback?.stop();
    playback = null;
    playingId = null;
  }

  let destroyed = false;
  let enrollAbort: AbortController | null = null;

  // The list is made anew each time a host is asked, whether or not anything in it changed.
  const hostKey = $derived(JSON.stringify(hosts.map((h) => [h.name, h.url, h.online])));
  $effect(() => {
    void hostKey;
    const hostList = untrack(() => hosts);
    const configured = settings.voiceHosts;
    let cancelled = false;
    void discoverVoiceHosts(hostList).then((list) => {
      if (cancelled) return;
      readyVoiceHosts = list.filter((h) => h.voice).map((h) => h.name);
      const targets = pickVoiceTargets(list, configured, 0);
      voiceTargets = targets;
      void fetchSpeakerStatus(targets).then((st) => {
        if (!cancelled) speakerStatus = st;
      });
    });
    return () => {
      cancelled = true;
    };
  });

  onDestroy(() => {
    // Not every browser tells a field that is removed that it lost the focus.
    commit('voiceHosts');
    commit('voiceKeywords');
    destroyed = true;
    enrollAbort?.abort();
    enrollAbort = null;
    stopPlayback();
    disarm();
  });

  let keywordsEl = $state<HTMLTextAreaElement>();

  function resizeKeywords(): void {
    if (!keywordsEl) return;
    keywordsEl.style.height = 'auto';
    keywordsEl.style.height = `${Math.max(120, keywordsEl.scrollHeight)}px`;
  }

  $effect(() => {
    void settings.voiceKeywords;
    resizeKeywords();
  });

  function patchVoice(patch: Partial<Pick<AppSettings, 'voiceHosts' | 'voiceLanguage' | 'voiceKeywords'>>): void {
    onchange({ ...settings, ...patch, updatedAt: nextStamp(settings) });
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

  function formatEnrollNote(samples: number, simAfter: number | null): string {
    const sim = simAfter === null ? '' : ` · sim ${simAfter >= 0 ? '+' : ''}${simAfter.toFixed(2)}`;
    return `Saved (${samples} samples${sim})`;
  }

  async function addVoiceSample(): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    stopPlayback();
    const ctl = new AbortController();
    const alive = (): boolean => !destroyed && !ctl.signal.aborted;
    enrollAbort = ctl;
    enrollBusy = true;
    enrollNote = 'Allow microphone…';
    try {
      const pcm = await recordPcmSample(
        5,
        (rem) => {
          if (alive()) enrollNote = rem > 0 ? `Speak now… ${rem}s` : 'Saving voiceprint…';
        },
        ctl.signal,
      );
      if (!alive()) return;
      const res = await enrollSpeakerSample(voiceTargets, pcm, newSampleLabel);
      if (destroyed) return;
      newSampleLabel = '';
      enrollNote = [formatEnrollNote(res.samples, res.simAfter), ...res.failed].join(' · ');
      const st = await fetchSpeakerStatus(voiceTargets);
      if (!destroyed) speakerStatus = st;
    } catch (e: unknown) {
      if (alive()) enrollNote = errorMessage(e);
    } finally {
      if (enrollAbort === ctl) enrollAbort = null;
      if (!destroyed) enrollBusy = false;
    }
  }

  async function renameVoiceSample(id: string, input: HTMLInputElement): Promise<void> {
    if (voiceTargets.length === 0) return;
    const label = input.value;
    try {
      await renameSpeakerSample(voiceTargets, id, label);
      enrollNote = '';
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    }
    speakerStatus = await fetchSpeakerStatus(voiceTargets);
  }

  async function removeVoiceSample(id: string): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    if (playingId === id) stopPlayback();
    enrollBusy = true;
    try {
      await deleteSpeakerSample(voiceTargets, id);
      enrollNote = '';
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    } finally {
      enrollBusy = false;
    }
    // Some hosts may have done it.
    speakerStatus = await fetchSpeakerStatus(voiceTargets);
  }

  async function clearVoiceSamples(): Promise<void> {
    if (enrollBusy || voiceTargets.length === 0) return;
    stopPlayback();
    enrollBusy = true;
    try {
      await clearSpeakerSamples(voiceTargets);
      enrollNote = 'Cleared';
    } catch (e: unknown) {
      enrollNote = errorMessage(e);
    } finally {
      enrollBusy = false;
    }
    speakerStatus = await fetchSpeakerStatus(voiceTargets);
  }
</script>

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
      value={typing.voiceHosts ?? settings.voiceHosts}
      oninput={(e) => { typing.voiceHosts = e.currentTarget.value; }}
      onblur={() => { commit('voiceHosts'); }}
      onchange={() => { commit('voiceHosts'); }}
      placeholder="auto (e.g. host-a, host-b)"
    />
  </label>
  <label class="voice-field">
    <span class="setting-sub">Keywords (comma or newline separated)</span>
    <textarea
      bind:this={keywordsEl}
      class="voice-input voice-keywords"
      rows="5"
      value={typing.voiceKeywords ?? settings.voiceKeywords}
      onblur={() => { commit('voiceKeywords'); }}
      onchange={() => { commit('voiceKeywords'); }}
      placeholder="overlord, agy, codex, tmux..."
      oninput={(e) => { typing.voiceKeywords = e.currentTarget.value; resizeKeywords(); }}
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
                onchange={(e) => { void renameVoiceSample(item.id, e.currentTarget); }}
              />
              <span class="sample-dur">{item.durationSec.toFixed(1)}s</span>
              <button
                type="button"
                class="sample-btn del"
                class:danger-armed={armedAction === `del:${item.id}`}
                disabled={enrollBusy}
                aria-label={`Delete ${item.label || item.id}`}
                onclick={() => { armOrRun(`del:${item.id}`, () => { void removeVoiceSample(item.id); }); }}
              >{#if armedAction === `del:${item.id}`}Del?{:else}<CloseIcon size={12} />{/if}</button>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .voice-section { display:flex; flex-direction:column; gap:10px; padding-top:10px; border-top:1px solid var(--line); }
  .setting-row { display:flex; align-items:center; justify-content:space-between; gap:12px; }
  .setting-info { display:flex; flex-direction:column; gap:2px; min-width:0; }
  .setting-title { font-family:var(--mono); font-weight:600; font-size:calc(13px * var(--ui-scale, 1)); line-height:1.3; color:var(--fg); }
  .setting-sub { font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1.3; color:var(--dim); }
  .voice-field { display:flex; flex-direction:column; gap:4px; }
  .voice-input { width:100%; padding:7px 9px; border:1px solid var(--line); border-radius:var(--r-control); background:var(--surface); color:var(--fg); font-family:var(--mono); font-size:calc(12px * var(--ui-scale, 1)); box-sizing:border-box; }
  .voice-input:focus { outline:none; border-color:var(--accent-solid); }
  .voice-keywords { resize:none; overflow:hidden; min-height:120px; line-height:1.45; }
  .voiceprint-box { display:flex; flex-direction:column; gap:8px; padding-top:8px; border-top:1px solid var(--line); }
  .sample-add { display:flex; align-items:center; gap:6px; }
  .sample-list { display:flex; flex-direction:column; gap:4px; }
  .sample-row { display:flex; align-items:center; gap:6px; padding:4px 6px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); }
  .sample-btn { flex:none; width:24px; height:24px; border-radius:var(--r-control); background:var(--ground); color:var(--fg); font-size:11px; display:flex; align-items:center; justify-content:center; }
  .sample-btn.del { color:var(--dim); }
  .sample-btn.del.danger-armed { width:auto; padding:0 6px; }
  .sample-btn:disabled { opacity:0.35; }
  .sample-label { flex:1; min-width:0; padding:2px 4px; border:0; border-radius:var(--r-mark); background:transparent; color:var(--fg); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); }
  .sample-label:focus { outline:none; background:var(--ground); }
  .sample-dur { flex:none; font-size:calc(10px * var(--ui-scale, 1)); color:var(--dim); font-variant-numeric:tabular-nums; }
  .push-toggle { flex:none; min-height:32px; padding:0 11px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-family:var(--mono); font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); line-height:1; display:inline-flex; align-items:center; gap:6px; }
  .push-toggle.active { background:var(--accent-bg); color:var(--work); box-shadow:inset 0 0 0 1px oklch(from var(--work) l c h / 0.45); }
  .reset-btn { flex:none; min-height:28px; padding:0 10px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); line-height:1; }
  .reset-btn:disabled { opacity:0.35; }
  .danger-armed { background:var(--err-strong); color:var(--on-solid); }
</style>
