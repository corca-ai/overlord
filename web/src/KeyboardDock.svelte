<script lang="ts">
  // Overlord's own keyboard under a touch screen, and who gets what is typed on it: a field
  // of the page that has focus, the voice composer, or the terminal in front.
  import { tick, untrack } from 'svelte';
  import type { VkbHandler } from './Detail.svelte';
  import type VirtualKeyboard from './VirtualKeyboard.svelte';
  import VoiceComposer from './VoiceComposer.svelte';
  import { typeWithoutAlt, watchFields, type FieldTyping } from './field-typing';
  import type { Session } from './protocol';
  import type { AppSettings } from './settings';
  import { takeLate } from './voice-stream';

  interface Props {
    /** Names the terminal in front; empty on the list. */
    target: string;
    session: Session | null;
    online: boolean;
    settings: AppSettings;
    hosts: { name: string; url: string; online: boolean }[];
    handler: () => VkbHandler | undefined;
    onsettings: () => void;
    /** Wanted for the terminal. A field brings the keyboard up regardless. */
    open: boolean;
    /** A document is read where the terminal was: nothing there takes what is typed. */
    reading: boolean;
    control: boolean;
    shown: boolean;
  }
  let { target, session, online, settings, hosts, handler, onsettings, reading, open = $bindable(), control = $bindable(), shown = $bindable() }: Props = $props();
  let destroyed = false;
  let field = $state.raw<FieldTyping | null>(null);
  let vkb = $state<VirtualKeyboard | undefined>(undefined);
  let Keyboard = $state.raw<typeof VirtualKeyboard | null>(null);
  let voice = $state<VoiceComposer>(), sent = $state<Record<string, string>>({});
  /** The terminal that is dictated to, and what was left unsent in the others. */
  let voiceFor = $state(''), unsent = $state<Record<string, string>>({});
  const voiceOpen = $derived(voiceFor !== '' && voiceFor === target);
  const wanted = $derived(field !== null || (open && target !== '' && (!reading || voiceOpen)));
  $effect(() => { shown = wanted && Keyboard !== null; });
  $effect(() => {
    if (wanted && !Keyboard) {
      void import('./VirtualKeyboard.svelte')
        .then((m) => { if (!destroyed) Keyboard = m.default; })
        .catch(() => { /* allow retry on next focus */ });
    }
  });
  $effect(() => () => { destroyed = true; });
  // Left open, the composer would turn the microphone on, or send what was said, in the next terminal.
  $effect(() => { if (!wanted || target !== untrack(() => voiceFor)) voiceFor = ''; untrack(() => { vkb?.disarm(); }); });
  $effect(() => watchFields({ flush, change: (next) => { field = next; control = false; } }));
  $effect(() => { if (field && Keyboard) void tick().then(() => { field?.reveal(); }); });

  export function flush(): void { vkb?.flush(); }
  const receiver = (): FieldTyping | VoiceComposer | VkbHandler | undefined => field ?? (voiceOpen && voice ? voice : handler());
  const releaseControl = (): void => { if (field || (voiceOpen && voice)) control = false; };
  function hide(): void {
    flush();
    if (field) field.node.blur();
    else { voiceFor = ''; open = false; }
  }
  function late(terminal: string, left: string, text: string): void {
    if (voiceOpen && voice && target === terminal) voice.late(left, text);
    else unsent = { ...unsent, [terminal]: takeLate(unsent[terminal] ?? '', left, text) };
  }
  function sendVoice(value: string): void {
    voiceFor = '';
    control = false;
    if (target) sent = { ...sent, [target]: value };
    handler()?.send(value);
  }
  function menu(id: string): void {
    flush();
    if (id === 'voice') voiceFor = target;
    else if (id === 'settings') onsettings();
    else if (id === 'files') handler()?.files();
    else location.reload();
  }
</script>

{#if wanted && Keyboard}
  <div class="vkb-dock">
    {#if voiceOpen}
      <VoiceComposer bind:this={voice} {hosts} voiceHosts={settings.voiceHosts} language={settings.voiceLanguage} keywords={settings.voiceKeywords}
        recentSent={sent[target] ?? ''} {session} onflush={flush} onsend={sendVoice} onclose={() => { voiceFor = ''; }}
        terminal={target} unsent={unsent[target] ?? ''} onleft={(terminal, text) => { unsent = { ...unsent, [terminal]: text }; }} onlate={late} />
    {/if}
    <Keyboard bind:this={vkb} disabled={field === null && (!online || !session)} {control}
      oncontrol={() => { flush(); control = !control; }}
      oncopy={() => { void (field ?? handler())?.copy(); }}
      onpaste={() => { void receiver()?.paste(); }}
      onhide={hide}
      ontext={(value, ime) => { releaseControl(); const to = receiver(); if (to && to === voice) typeWithoutAlt(to, value, ime); else to?.text(value, ime); }}
      onkey={(k) => { releaseControl(); return receiver()?.key(k); }}
      oncompose={(text) => { receiver()?.compose(text); }}
      onmenu={menu} />
  </div>
{/if}
