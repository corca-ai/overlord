<script lang="ts">
  // Overlord's own keyboard, as it looks. What its keys do is in `Typist`.
  import { onDestroy, onMount, untrack } from 'svelte';
  import './vkb.css';
  import { PageRow } from './page-row.svelte.ts';
  import { Typist } from './typist.svelte.ts';
  import type { ArcMenuId } from './vkb-arc-menu';
  import VkbBackspace from './VkbBackspace.svelte';
  import VkbBottomRow from './VkbBottomRow.svelte';
  import VkbLetters from './VkbLetters.svelte';
  import VkbModButton from './VkbModButton.svelte';
  import VkbNumRow from './VkbNumRow.svelte';
  import VkbSymbolPanel from './VkbSymbolPanel.svelte';

  interface Props {
    disabled: boolean;
    control: boolean;
    oncontrol: () => void;
    oncopy: () => void;
    onpaste: () => void;
    onhide: () => void;
    ontext: (text: string, ime?: boolean) => void;
    onkey: (key: string) => unknown;
    oncompose: (text: string) => void;
    onmenu?: ((id: ArcMenuId) => void) | undefined;
  }
  let { disabled, control, oncontrol, oncopy, onpaste, onhide, ontext, onkey, oncompose, onmenu }: Props = $props();

  const typist = new Typist({
    disabled: () => disabled,
    control: () => control,
    toggleControl: () => { oncontrol(); },
    text: (text, ime) => { ontext(text, ime); },
    key: (key) => onkey(key),
    compose: (text) => { oncompose(text); },
    hide: () => { onhide(); },
    menu: (id) => { onmenu?.(id); },
  });
  const emoji = new PageRow(), math = new PageRow();
  const caps = $derived(typist.shift === 'caps');
  let ready = $state(false);

  export const flush = (): void => { typist.flush(); };
  export const disarm = (): void => { typist.disarm(); };

  onMount(() => { requestAnimationFrame(() => { ready = true; }); });
  $effect(() => { if (disabled) untrack(() => { typist.reset(); }); });
  onDestroy(() => { typist.destroy(); });
</script>

{#snippet shiftKey()}
  <VkbModButton
    key={typist.shiftKey}
    label={caps ? '⇪' : '⇧'}
    ariaLabel={`${caps ? 'Caps Lock' : 'Shift'} · swipe up for Escape / Tab / Shift+Tab`}
    extraClass="vkb-shift"
    on={typist.shiftActive}
    ariaPressed={typist.shiftActive}
    hintText="⎋⇥⇤"
    topLabel="esc"
    popAlign="left"
    {disabled}
  />
{/snippet}

{#snippet bsKey()}
  <VkbBackspace {disabled} key={typist.backspace} />
{/snippet}

<div class="vkb" class:vkb-nub-mode={typist.arrows.open} class:vkb-arc-mode={typist.space.arc !== null} role="group" aria-label="Virtual keyboard" onpointerdown={(e) => { e.preventDefault(); }} onselectstart={(e) => { e.preventDefault(); }}>
  <VkbNumRow {typist} {disabled} {ready} {oncopy} {onpaste} />
  <VkbSymbolPanel {typist} {disabled} {ready} {emoji} {math} {shiftKey} {bsKey} />
  <VkbLetters {typist} {disabled} {shiftKey} {bsKey} />
  <VkbBottomRow {typist} {disabled} emojiPage={emoji.page} mathPage={math.page} onemojitab={(page) => { if (!disabled) emoji.turnTo(page); }} />
</div>
