<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import { errorMessage, type Session } from './protocol';
  import { isCoarsePointer } from './dom-guards';
  import {
    applyComposerKey,
    applyComposerText,
    buildVoiceContext,
    discoverVoiceHosts,
    pickVoiceTargets,
  } from './voice';
  import { mergeStreamText, startVoiceStream, type VoiceStreamHandle } from './voice-stream';

  interface HostEntry {
    name: string;
    url: string;
    online: boolean;
  }

  interface Props {
    hosts: readonly HostEntry[];
    voiceHosts: string;
    language: string;
    keywords: string;
    session: Session | null;
    onsend: (text: string) => void;
    onclose: () => void;
  }

  let { hosts, voiceHosts, language, keywords, session, onsend, onclose }: Props = $props();

  type Phase = 'idle' | 'recording' | 'finalizing';
  let phase = $state<Phase>('idle');
  let draft = $state('');
  let streamPrefix = '';
  let composing = $state('');
  let activeHost = $state('');
  let status = $state('');
  let error = $state('');
  let seconds = $state(0);
  let textarea = $state<HTMLTextAreaElement>();
  let streamHandle: VoiceStreamHandle | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let rrIndex = 0;
  let destroyed = false;
  let caretStart = 0;
  let caretEnd = 0;
  let syncing = false;

  function stopTimer(): void {
    clearInterval(timer);
    timer = undefined;
  }

  function syncCaretFromDom(): void {
    if (syncing || !textarea) return;
    caretStart = textarea.selectionStart ?? draft.length;
    caretEnd = textarea.selectionEnd ?? caretStart;
  }

  function selectionRange(): [number, number] {
    const max = draft.length;
    return [Math.max(0, Math.min(max, caretStart)), Math.max(0, Math.min(max, caretEnd))];
  }

  function focusCaret(start: number, end = start): void {
    if (!textarea) return;
    syncing = true;
    textarea.setSelectionRange(start, end);
    if (document.activeElement !== textarea) textarea.focus({ preventScroll: true });
    textarea.setSelectionRange(start, end);
    syncing = false;
  }

  function applyEdit(nextValue: string, caret: number, focus = false): void {
    syncing = true;
    draft = nextValue;
    caretStart = caret;
    caretEnd = caret;
    if (textarea) {
      textarea.value = nextValue;
      if (focus) focusCaret(caret);
      else textarea.setSelectionRange(caret, caret);
    }
    syncing = false;
    void tick().then(() => {
      if (!textarea) return;
      if (focus) focusCaret(caretStart, caretEnd);
      else {
        syncing = true;
        textarea.setSelectionRange(caretStart, caretEnd);
        syncing = false;
      }
    });
  }

  export function text(value: string): void {
    composing = '';
    const res = applyComposerText(draft, selectionRange(), value);
    applyEdit(res.value, res.caret, true);
  }

  export function key(k: string): void {
    composing = '';
    const res = applyComposerKey(draft, selectionRange(), k);
    if (res === 'cancel') {
      close();
      return;
    }
    if (res) applyEdit(res.value, res.caret, true);
  }

  export function compose(value: string): void {
    composing = value;
    if (value) focusCaret(caretStart);
  }

  export function paste(): void {
    void navigator.clipboard?.readText().then((clip) => {
      if (clip) text(clip);
    }).catch(() => {});
  }

  async function startRecording(): Promise<void> {
    if (phase !== 'idle') return;
    error = '';
    status = '';
    activeHost = '';
    seconds = 0;
    streamPrefix = draft;
    phase = 'recording';
    timer = setInterval(() => {
      seconds += 1;
    }, 1000);
    try {
      const discovered = await discoverVoiceHosts(hosts);
      const targets = pickVoiceTargets(discovered, voiceHosts, rrIndex++);
      const context = buildVoiceContext(keywords, session);
      const handle = await startVoiceStream(
        targets,
        { language, context },
        {
          onReady: (host) => {
            if (!destroyed) activeHost = host;
          },
          onPartial: (liveText) => {
            if (destroyed || phase !== 'recording') return;
            const merged = mergeStreamText(streamPrefix, liveText);
            applyEdit(merged, merged.length);
          },
          onError: (msg) => {
            if (!destroyed) error = msg;
          },
        },
      );
      if (destroyed || phase !== 'recording') {
        handle.cancel();
        return;
      }
      streamHandle = handle;
    } catch (e: unknown) {
      stopTimer();
      if (!destroyed) {
        phase = 'idle';
        error = errorMessage(e);
      }
    }
  }

  async function stopAndFinalize(): Promise<void> {
    if (phase !== 'recording') return;
    focusCaret(draft.length);
    const active = streamHandle;
    streamHandle = null;
    stopTimer();
    if (!active) {
      phase = 'idle';
      return;
    }
    phase = 'finalizing';
    error = '';
    status = 'Finalizing…';
    try {
      const res = await active.finish();
      if (destroyed) return;
      const merged = mergeStreamText(streamPrefix, res.text);
      applyEdit(merged, merged.length, true);
      status = `${res.host} · ${(res.elapsedMs / 1000).toFixed(2)}s`;
    } catch (e: unknown) {
      if (!destroyed) {
        error = errorMessage(e);
        status = '';
      }
    } finally {
      if (!destroyed) phase = 'idle';
    }
  }

  function cancelRecording(): void {
    stopTimer();
    streamHandle?.cancel();
    streamHandle = null;
    phase = 'idle';
  }

  function close(): void {
    cancelRecording();
    onclose();
  }

  function submit(): void {
    const final = (draft + composing).trim();
    if (!final) return;
    cancelRecording();
    onsend(final);
  }

  function formatDuration(sec: number): string {
    return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, '0')}`;
  }

  onMount(() => {
    void startRecording();
  });

  onDestroy(() => {
    destroyed = true;
    cancelRecording();
  });
</script>

<div class="voice-composer" role="region" aria-label="Voice input">
  <div class="voice-bar">
    <div class="voice-state">
      {#if phase === 'recording'}
        <span class="voice-dot" aria-hidden="true"></span>
        <span class="voice-label">
          {activeHost ? `Live (${activeHost}) ${formatDuration(seconds)}` : `Connecting… ${formatDuration(seconds)}`}
        </span>
      {:else if phase === 'finalizing'}
        <span class="voice-label">{status || 'Finalizing…'}</span>
      {:else if error}
        <span class="voice-err" role="alert">{error}</span>
      {:else}
        <span class="voice-meta">{status || (composing ? `IME: ${composing}` : 'Edit with keyboard or record more')}</span>
      {/if}
    </div>
    <div class="voice-actions">
      {#if phase === 'recording'}
        <button type="button" class="voice-btn stop" onclick={() => { void stopAndFinalize(); }}>Done</button>
      {:else}
        <button type="button" class="voice-btn" disabled={phase === 'finalizing'} aria-label="Record voice" onclick={() => { void startRecording(); }}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="9" y="2" width="6" height="12" rx="3" />
            <path d="M5 10a7 7 0 0 0 14 0" />
            <path d="M12 17v5" />
          </svg>
        </button>
      {/if}
      <button type="button" class="voice-btn send" disabled={phase !== 'idle' || !(draft + composing).trim()} onclick={submit}>Send</button>
      <button type="button" class="voice-btn close" aria-label="Close voice input" onclick={close}>✕</button>
    </div>
  </div>
  <div class="voice-input-wrap">
    <textarea
      bind:this={textarea}
      bind:value={draft}
      class="voice-textarea"
      rows="2"
      inputmode={isCoarsePointer() ? 'none' : 'text'}
      placeholder={phase === 'recording' ? 'Speak now — text streams live…' : 'Recognized text appears here…'}
      aria-label="Voice transcript"
      onclick={syncCaretFromDom}
      onkeyup={syncCaretFromDom}
      onselect={syncCaretFromDom}
      oninput={syncCaretFromDom}
    ></textarea>
    {#if composing}
      <span class="voice-preedit" aria-live="polite">{composing}</span>
    {/if}
  </div>
</div>

<style>
  .voice-composer {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px 6px;
    background: var(--bg);
    border-top: 1px solid var(--line);
  }
  .voice-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 28px;
  }
  .voice-state {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    flex: 1;
    font-size: calc(12px * var(--ui-scale, 1));
  }
  .voice-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    background: var(--err);
    animation: voice-pulse 1.1s ease-in-out infinite;
  }
  .voice-label {
    color: var(--fg);
    font-weight: 600;
    white-space: nowrap;
  }
  .voice-meta {
    color: var(--dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .voice-err {
    color: var(--err);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .voice-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .voice-btn {
    height: 28px;
    padding: 0 10px;
    border-radius: 7px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--fg);
    font-size: calc(12px * var(--ui-scale, 1));
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
  }
  .voice-btn:disabled {
    opacity: 0.45;
  }
  .voice-btn.stop {
    background: oklch(0.56 0.19 25);
    border-color: oklch(0.64 0.19 25);
    color: oklch(0.98 0 0);
  }
  .voice-btn.send {
    background: oklch(0.54 0.14 250);
    border-color: oklch(0.66 0.15 250);
    color: var(--accent-fg);
  }
  .voice-btn.close {
    width: 28px;
    padding: 0;
    color: var(--dim);
  }
  .voice-input-wrap {
    position: relative;
  }
  .voice-textarea {
    width: 100%;
    min-height: 46px;
    max-height: 110px;
    padding: 7px 9px;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--fg);
    font: inherit;
    font-size: calc(13px * var(--ui-scale, 1));
    line-height: 1.4;
    resize: none;
    box-sizing: border-box;
  }
  .voice-textarea:focus {
    outline: none;
    border-color: oklch(0.62 0.14 250);
  }
  .voice-preedit {
    position: absolute;
    right: 8px;
    bottom: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: oklch(0.32 0.08 250);
    color: var(--accent-fg);
    font-size: calc(12px * var(--ui-scale, 1));
    pointer-events: none;
  }
  @keyframes voice-pulse {
    0%, 100% { opacity: 1; transform: scale(1); }
    50% { opacity: 0.4; transform: scale(0.85); }
  }
</style>
