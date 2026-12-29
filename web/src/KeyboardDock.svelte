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
  import { Dictations } from './dictation.svelte.ts';
  import { buildVoiceContext, discoverVoiceHosts, pickVoiceTargets } from './voice';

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
  /** What was sent last to each terminal, which helps to recognize what comes next. */
  const sent = new Map<string, string>();
  /** Whose turn it is among the voice hosts. */
  let turn = 0;
  const dictations = new Dictations({
    targets: async () => pickVoiceTargets(await discoverVoiceHosts(hosts), settings.voiceHosts, turn++),
    hints: () => ({ language: settings.voiceLanguage, context: buildVoiceContext(settings.voiceKeywords, session, sent.get(target) ?? '') }),
    flush,
  });
  const dictation = $derived(dictations.of(target));
  const wanted = $derived(field !== null || (open && target !== '' && (!reading || dictation !== null)));
  $effect(() => { shown = wanted && Keyboard !== null; });
  $effect(() => {
    if (wanted && !Keyboard) {
      void import('./VirtualKeyboard.svelte')
        .then((m) => { if (!destroyed) Keyboard = m.default; })
        .catch(() => { /* allow retry on next focus */ });
    }
  });
  $effect(() => () => { destroyed = true; });
  $effect(() => { const front = wanted ? target : ''; untrack(() => { dictations.front(front); vkb?.disarm(); }); });
  $effect(() => watchFields({ flush, change: (next) => { field = next; control = false; } }));
  $effect(() => { if (field && Keyboard) void tick().then(() => { field?.reveal(); }); });

  export function flush(): void { vkb?.flush(); }
  function dictate(key: string): void { if (dictation?.key(key) === false) close(); }
  const words = { text: (value: string) => { dictation?.text(value); }, key: dictate, compose: (value: string) => { dictation?.compose(value); }, paste: () => { void navigator.clipboard?.readText().then((clip) => { if (clip) dictation?.text(clip); }).catch(() => {}); } };
  const receiver = (): FieldTyping | typeof words | VkbHandler | undefined => field ?? (dictation ? words : handler());
  const releaseControl = (): void => { if (field || dictation) control = false; };
  function hide(): void {
    flush();
    if (field) field.node.blur();
    else { dictations.front(''); open = false; }
  }
  function close(): void { dictations.end(); }
  function sendVoice(): void {
    const value = dictations.end();
    if (!value) return;
    control = false;
    if (target) sent.set(target, value);
    handler()?.send(value);
  }
  function menu(id: string): void {
    flush();
    if (id === 'voice') dictations.open(target);
    else if (id === 'settings') onsettings();
    else if (id === 'files') handler()?.files();
    else location.reload();
  }
</script>

{#if wanted && Keyboard}
  <div class="vkb-dock">
    {#if dictation}
      <VoiceComposer {dictation} onflush={flush} onsend={sendVoice} onclose={close} />
    {/if}
    <Keyboard bind:this={vkb} disabled={field === null && (!online || !session)} {control}
      oncontrol={() => { flush(); control = !control; }}
      oncopy={() => { void (field ?? handler())?.copy(); }}
      onpaste={() => { void receiver()?.paste(); }}
      onhide={hide}
      ontext={(value, ime) => { releaseControl(); const to = receiver(); if (to === words) typeWithoutAlt(to, value, ime); else to?.text(value, ime); }}
      onkey={(k) => { releaseControl(); return receiver()?.key(k); }}
      oncompose={(text) => { receiver()?.compose(text); }}
      onmenu={menu} />
  </div>
{/if}
