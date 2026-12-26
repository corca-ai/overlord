<script lang="ts" module>
  /** Whose turn it is among the voice hosts. The composer itself lasts for one dictation. */
  let turn = 0;
</script>

<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import { errorMessage, type Session } from './protocol';
  import { isCoarsePointer } from './dom-guards';
  import {
    applyComposerKey,
    applyComposerText,
    buildVoiceContext,
    discoverVoiceHosts,
    pickVoiceTargets,
    type VoiceTarget,
  } from './voice';
  import { mergeStreamText, takeLate, startVoiceStream, type VoiceStreamHandle } from './voice-stream';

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
    recentSent?: string;
    session: Session | null;
    onflush?: () => void;
    onsend: (text: string) => void;
    onclose: () => void;
    /** The terminal this is for, and what was dictated to it before somebody went to another. */
    terminal?: string;
    unsent?: string;
    /** The composer goes. `text` is what nobody has sent or discarded. */
    onleft?: (terminal: string, text: string) => void;
    /** The rest was recognized after that: `text` takes the place of what was left. */
    onlate?: (terminal: string, left: string, text: string) => void;
  }

  let { hosts, voiceHosts, language, keywords, recentSent = '', session, onflush, onsend, onclose, terminal = '', unsent = '', onleft, onlate }: Props = $props();

  type Phase = 'idle' | 'recording' | 'finalizing';
  let phase = $state<Phase>('idle');
  const place = untrack(() => terminal);
  let draft = $state(untrack(() => unsent));
  /** The draft as it is now: a component being removed reads its state as it was before that. */
  let latest = untrack(() => unsent);
  let done = false;
  let left = '';
  let streamPrefix = '';
  let composing = $state('');
  let activeHost = $state('');
  let status = $state('');
  let error = $state('');
  let seconds = $state(0);
  let textarea = $state<HTMLTextAreaElement>();
  let mirror = $state<HTMLDivElement>();
  let streamHandle: VoiceStreamHandle | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let destroyed = false;
  /** The microphone is on. */
  let hearing = $state(false);
  let caretStart = $state(0);
  let caretEnd = $state(0);
  let syncing = false;

  function syncScroll(): void {
    if (mirror && textarea) mirror.scrollTop = textarea.scrollTop;
  }

  function handleTextareaPointerDown(): void {
    if (composing) onflush?.();
  }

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
    draft = latest = nextValue;
    caretStart = caret;
    caretEnd = caret;
    if (textarea) {
      textarea.value = nextValue;
      if (focus) focusCaret(caret);
      else textarea.setSelectionRange(caret, caret);
      syncScroll();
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
      syncScroll();
    });
  }

  // What is recognized replaces all that was said since the recording began, and would take
  // an edit with it.
  export function text(value: string): void {
    if (phase !== 'idle') return;
    composing = '';
    const res = applyComposerText(draft, selectionRange(), value);
    applyEdit(res.value, res.caret, true);
  }

  export function key(k: string): void {
    if (phase !== 'idle' && k !== 'Escape') return;
    composing = '';
    const res = applyComposerKey(draft, selectionRange(), k);
    if (res === 'cancel') {
      close();
      return;
    }
    if (res) applyEdit(res.value, res.caret, true);
  }

  export function compose(value: string): void {
    if (phase !== 'idle') return;
    composing = value;
    if (value) focusCaret(caretStart);
  }

  /** What was dictated here before somebody left and came back. */
  export function late(was: string, words: string): void {
    streamPrefix = takeLate(streamPrefix, was, words);
    const next = takeLate(draft, was, words);
    applyEdit(next, next.length);
  }

  export function paste(): void {
    void navigator.clipboard?.readText().then((clip) => {
      if (clip) text(clip);
    }).catch(() => {});
  }

  let recordSeq = 0;

  /** Back to typing. What the keyboard was composing meanwhile goes the way of all that was typed then. */
  function rest(): void {
    if (destroyed || phase === 'idle') return;
    onflush?.();
    phase = 'idle';
  }

  function startRecording(): void {
    if (phase !== 'idle') return;
    // The syllable being composed belongs before what is about to be said.
    onflush?.();
    const seq = ++recordSeq;
    const current = (): boolean => !destroyed && seq === recordSeq;
    error = '';
    status = '';
    activeHost = '';
    hearing = false;
    seconds = 0;
    composing = '';
    streamPrefix = draft;
    phase = 'recording';
    const context = buildVoiceContext(keywords, session, recentSent);
    const targets = async (): Promise<VoiceTarget[]> => pickVoiceTargets(await discoverVoiceHosts(hosts), voiceHosts, turn++);
    streamHandle = startVoiceStream(targets, { language, context }, {
      onHearing: () => {
        if (!current()) return;
        hearing = true;
        timer = setInterval(() => { seconds += 1; }, 1000);
      },
      onReady: (host) => { if (current()) activeHost = host; },
      onPartial: (liveText) => {
        if (!current()) return;
        const merged = mergeStreamText(streamPrefix, liveText);
        applyEdit(merged, merged.length);
      },
      onError: (msg) => { if (current()) error = msg; },
      onLost: (msg) => { if (current()) void stopAndFinalize().then(() => { if (!destroyed && phase === 'idle') error = msg; }); },
      onFailed: (e) => {
        if (!current()) return;
        stopTimer();
        streamHandle = null;
        rest();
        error = errorMessage(e);
      },
    });
  }

  async function stopAndFinalize(): Promise<void> {
    if (phase !== 'recording') return;
    // Without a microphone nothing was said yet.
    if (!hearing) { cancelRecording(); return; }
    recordSeq += 1;
    focusCaret(draft.length);
    const active = streamHandle;
    streamHandle = null;
    stopTimer();
    if (!active) {
      rest();
      return;
    }
    phase = 'finalizing';
    error = '';
    status = 'Finalizing…';
    try {
      const res = await active.finish();
      const merged = mergeStreamText(streamPrefix, res.text);
      if (destroyed) {
        if (!done) onlate?.(place, left, merged.trim());
        return;
      }
      applyEdit(merged, merged.length, true);
      status = `${res.host} · ${(res.elapsedMs / 1000).toFixed(2)}s`;
      if (res.incomplete) error = 'Some speech may be missing: check the text';
    } catch (e: unknown) {
      if (!destroyed) {
        error = errorMessage(e);
        status = '';
      }
    } finally {
      rest();
    }
  }

  function cancelRecording(): void {
    recordSeq += 1;
    stopTimer();
    streamHandle?.cancel();
    streamHandle = null;
    rest();
  }

  // Whatever the keyboard is composing belongs here, not to the terminal that gets the keys next.
  function close(): void {
    onflush?.();
    cancelRecording();
    done = true;
    onclose();
  }

  function submit(): void {
    onflush?.();
    const final = (draft + composing).trim();
    if (!final) return;
    cancelRecording();
    done = true;
    onsend(final);
  }

  const recordingLabel = $derived.by(() => {
    if (!hearing) return 'Starting the microphone…';
    return activeHost ? `Live (${activeHost}) ${formatDuration(seconds)}` : `Listening, connecting… ${formatDuration(seconds)}`;
  });

  function formatDuration(sec: number): string {
    return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, '0')}`;
  }

  onMount(() => {
    startRecording();
  });

  onDestroy(() => {
    destroyed = true;
    cancelRecording();
    left = done ? '' : latest.trim();
    onleft?.(place, left);
  });
</script>

<div class="voice-composer" role="region" aria-label="Voice input">
  <div class="voice-bar">
    <div class="voice-state">
      {#if phase === 'recording'}
        <span class="voice-dot" aria-hidden="true"></span>
        <span class="voice-label">
          {recordingLabel}
        </span>
        {#if error}<span class="voice-err" role="alert">{error}</span>{/if}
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
        <button type="button" class="voice-btn" disabled={phase === 'finalizing'} aria-label="Record voice" onclick={startRecording}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="9" y="2" width="6" height="12" rx="3" />
            <path d="M5 10a7 7 0 0 0 14 0" />
            <path d="M12 17v5" />
          </svg>
        </button>
      {/if}
      <button type="button" class="voice-btn send" disabled={phase !== 'idle' || !(draft + composing).trim()} onclick={submit}>Send</button>
      <button type="button" class="voice-btn close" aria-label="Close voice input" onclick={close}><CloseIcon /></button>
    </div>
  </div>
  <div class="voice-input-wrap">
    <div bind:this={mirror} class="voice-mirror" aria-hidden="true">
      {draft.slice(0, caretStart)}{#if composing}<mark class="voice-ime">{composing}</mark>{/if}{#if phase === 'idle'}<span class="voice-caret"></span>{/if}{draft.slice(caretStart)}{'\n'}
    </div>
    <textarea
      bind:this={textarea}
      bind:value={draft}
      readonly={phase !== 'idle'}
      class="voice-textarea"
      rows="2"
      inputmode={isCoarsePointer() ? 'none' : 'text'}
      placeholder={phase === 'recording' && hearing ? 'Speak now — text streams live…' : 'Recognized text appears here…'}
      aria-label="Voice transcript"
      onpointerdown={handleTextareaPointerDown}
      onclick={syncCaretFromDom}
      onkeyup={syncCaretFromDom}
      onselect={syncCaretFromDom}
      oninput={(e) => { latest = e.currentTarget.value; syncCaretFromDom(); }}
      onscroll={syncScroll}
    ></textarea>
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
    background: var(--record);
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
    border-radius: var(--r-control);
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
    background: var(--record-solid);
    border-color: var(--record);
    color: var(--on-solid);
  }
  .voice-btn.send {
    background: var(--accent-solid);
    border-color: var(--work);
    color: var(--on-solid);
  }
  .voice-btn.close {
    width: 28px;
    padding: 0;
    color: var(--dim);
  }
  .voice-input-wrap {
    position: relative;
    border-radius: var(--r-panel);
    background: var(--surface); box-shadow:var(--raised);
  }
  .voice-mirror {
    position: absolute;
    inset: 0;
    padding: 7px 9px;
    border: 1px solid transparent;
    color: var(--fg);
    font: inherit;
    font-size: calc(13px * var(--ui-scale, 1));
    line-height: 1.4;
    white-space: pre-wrap;
    overflow-wrap: break-word;
    word-break: break-word;
    overflow: hidden;
    pointer-events: none;
    box-sizing: border-box;
  }
  .voice-ime {
    background: var(--accent-bg-press);
    color: var(--accent-fg);
    border-radius: var(--r-mark);
    text-decoration: underline;
  }
  .voice-caret {
    display: inline-block;
    width: 2px;
    height: 1.15em;
    margin: 0 -1px -0.2em;
    background: var(--work);
    vertical-align: baseline;
    animation: voice-blink 1s step-end infinite;
  }
  .voice-textarea {
    position: relative;
    display: block;
    width: 100%;
    min-height: 46px;
    max-height: 110px;
    padding: 7px 9px;
    border-radius: var(--r-panel);
    border: 1px solid var(--line);
    background: transparent;
    color: transparent;
    caret-color: transparent;
    font: inherit;
    font-size: calc(13px * var(--ui-scale, 1));
    line-height: 1.4;
    white-space: pre-wrap;
    overflow-wrap: break-word;
    word-break: break-word;
    resize: none;
    box-sizing: border-box;
  }
  .voice-textarea::placeholder {
    color: var(--dim);
    opacity: 1;
  }
  .voice-textarea::selection {
    background: oklch(from var(--accent-solid) l c h / 0.35);
    color: transparent;
  }
  .voice-textarea:focus {
    outline: none;
    border-color: var(--accent-solid);
  }
  @keyframes voice-blink {
    0%, 50% { opacity: 1; }
    50.01%, 100% { opacity: 0; }
  }
  @keyframes voice-pulse {
    0%, 100% { opacity: 1; transform: scale(1); }
    50% { opacity: 0.4; transform: scale(0.85); }
  }
</style>
