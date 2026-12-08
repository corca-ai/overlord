<script lang="ts">
  import DirectionPad from './DirectionPad.svelte';
  import { toolbarButton } from './toolbar-button';
  import { shiftedKey } from './terminal-input';

  interface Props {
    enabled: boolean;
    preview: boolean;
    copyMode: boolean;
    live: boolean;
    control: boolean;
    textarea: HTMLTextAreaElement | undefined;
    shifted: () => boolean;
    onback: () => void;
    onfollow: () => void;
    ontext: () => void;
    onpaste: () => void;
    ontogglecontrol: () => void;
    onkey: (key: string) => Promise<boolean>;
    onvkbflush?: (() => void) | undefined;
  }

  let {
    enabled,
    preview,
    copyMode,
    live,
    control,
    textarea,
    shifted,
    onback,
    onfollow,
    ontext,
    onpaste,
    ontogglecontrol,
    onkey,
    onvkbflush,
  }: Props = $props();

  const keys = [{ key: 'Escape', label: 'esc' }, { key: 'Ctrl', label: 'ctrl' }, { key: 'Tab', label: 'tab' }];

  function bindShortcut(node: HTMLButtonElement, key: string): { destroy: () => void } {
    return toolbarButton(node, {
      input: () => textarea,
      shift: shifted,
      activate: ({ shift }) => {
        if (key === 'paste') { onpaste(); return; }
        onvkbflush?.();
        if (key === 'back') onback();
        else if (key === 'follow') onfollow();
        else if (key === 'text') ontext();
        else if (key === 'Ctrl') ontogglecontrol();
        else void onkey(shiftedKey(key, shift || shifted()));
      },
    });
  }
</script>

<div id="keys">
  <div class="key-shortcuts">
    <button id="back" aria-label="back" title="Back to list" use:bindShortcut={'back'}><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 18-6-6 6-6"/></svg></button>
    {#if copyMode}<button id="followbtn" use:bindShortcut={'follow'} disabled={!enabled || !live}>live↓</button>{/if}
    {#each keys as { key, label } (key)}
      {#if key === 'Tab'}<DirectionPad disabled={!enabled || preview} input={textarea} shift={shifted} onkey={(direction, shift) => { onvkbflush?.(); return onkey(shiftedKey(direction, shift)); }} />{/if}
      <button data-key={key} use:bindShortcut={key} class:ctrl-on={key === 'Ctrl' && control} aria-pressed={key === 'Ctrl' ? control : undefined} disabled={!enabled}>{label}</button>
    {/each}
    <button data-action="text" aria-label="View terminal text" title="View as text · copy" use:bindShortcut={'text'} disabled={!enabled}><svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/></svg></button>
  </div>
</div>
