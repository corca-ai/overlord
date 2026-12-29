<script lang="ts">
  // A dictation as it looks. The words themselves are in `Dictation`.
  import { onDestroy, tick, untrack } from 'svelte';
  import CloseIcon from './CloseIcon.svelte';
  import type { Dictation } from './dictation.svelte.ts';
  import { isCoarsePointer } from './dom-guards';

  interface Props {
    dictation: Dictation;
    onflush: () => void;
    onsend: () => void;
    onclose: () => void;
  }
  let { dictation, onflush, onsend, onclose }: Props = $props();
  // Gone from the page, it still has to let go of the one it showed.
  const own = untrack(() => dictation);
  const { phase, draft, composing, error, status } = $derived(dictation);
  let textarea = $state<HTMLTextAreaElement>();
  let mirror = $state<HTMLDivElement>();
  let placing = false;

  function syncScroll(): void {
    if (mirror && textarea) mirror.scrollTop = textarea.scrollTop;
  }

  function syncCaret(): void {
    if (!placing && textarea) dictation.shown(textarea.value, textarea.selectionStart, textarea.selectionEnd);
  }

  /** The field shows the words, and the caret where it belongs. */
  function place(focus: boolean): void {
    if (!textarea) return;
    placing = true;
    if (textarea.value !== dictation.draft) textarea.value = dictation.draft;
    if (focus && document.activeElement !== textarea) textarea.focus({ preventScroll: true });
    textarea.setSelectionRange(...dictation.caret);
    placing = false;
    syncScroll();
  }
  own.onedit = (focus) => {
    place(focus);
    void tick().then(() => { place(focus); });
  };
  onDestroy(() => { own.onedit = () => {}; });
</script>

<div class="voice-composer" role="region" aria-label="Voice input">
  <div class="voice-bar">
    <div class="voice-state">
      {#if phase === 'recording'}
        <span class="voice-dot" aria-hidden="true"></span>
        <span class="voice-label">
          {dictation.label}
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
        <button type="button" class="voice-btn stop" onclick={() => { void dictation.finish(); }}>Done</button>
      {:else}
        <button type="button" class="voice-btn" disabled={phase === 'finalizing'} aria-label="Record voice" onclick={dictation.record}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="9" y="2" width="6" height="12" rx="3" />
            <path d="M5 10a7 7 0 0 0 14 0" />
            <path d="M12 17v5" />
          </svg>
        </button>
      {/if}
      <button type="button" class="voice-btn send" disabled={phase !== 'idle' || !(draft + composing).trim()} onclick={onsend}>Send</button>
      <button type="button" class="voice-btn close" aria-label="Close voice input" onclick={onclose}><CloseIcon /></button>
    </div>
  </div>
  <div class="voice-input-wrap">
    <div bind:this={mirror} class="voice-mirror" aria-hidden="true">
      {draft.slice(0, dictation.caret[0])}{#if composing}<mark class="voice-ime">{composing}</mark>{/if}{#if phase === 'idle'}<span class="voice-caret"></span>{/if}{draft.slice(dictation.caret[0])}{'\n'}
    </div>
    <textarea
      bind:this={textarea}
      value={draft}
      readonly={phase !== 'idle'}
      class="voice-textarea"
      rows="2"
      inputmode={isCoarsePointer() ? 'none' : 'text'}
      placeholder={phase === 'recording' && dictation.hearing ? 'Speak now — text streams live…' : 'Recognized text appears here…'}
      aria-label="Voice transcript"
      onpointerdown={() => { if (composing) onflush(); }}
      onclick={syncCaret}
      onkeyup={syncCaret}
      onselect={syncCaret}
      oninput={syncCaret}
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
