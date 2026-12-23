<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import type { Link } from './links';
  import { onEscapeCapture } from './dom-guards';
  import { copyLabel, type CopyNote } from './terminal-copy';

  export interface LinkMenu {
    link: Link;
    left: number;
    top: number;
    below: boolean;
    note: string;
  }

  interface Props {
    linkMenu: LinkMenu | null;
    copyNote: CopyNote | null;
    pasteSheet: boolean;
    oncopy: () => void;
    oncloselinkmenu: () => void;
    onclosepaste: () => void;
    onpasteclipboard: () => void;
    onpastetext: (text: string) => void;
  }

  let {
    linkMenu,
    copyNote,
    pasteSheet,
    oncopy,
    oncloselinkmenu,
    onclosepaste,
    onpasteclipboard,
    onpastetext,
  }: Props = $props();

  let copied = $state<'' | 'done' | 'failed'>('');
  let copyTimer: ReturnType<typeof setTimeout> | undefined;

  async function copyText(value: string | undefined, then?: () => void): Promise<void> {
    if (!value) return;
    let ok = true;
    try { await navigator.clipboard.writeText(value); } catch { ok = false; }
    copied = ok ? 'done' : 'failed';
    clearTimeout(copyTimer);
    // The confirmation stays a moment; a menu that has done its job then closes.
    copyTimer = setTimeout(() => { copied = ''; if (ok) then?.(); }, ok ? 700 : 2000);
  }

  $effect(() => {
    void linkMenu;
    clearTimeout(copyTimer);
    copied = '';
    return () => { clearTimeout(copyTimer); };
  });

  $effect(() => {
    if (!pasteSheet) return;
    return onEscapeCapture((e) => {
      e.preventDefault();
      e.stopPropagation();
      onclosepaste();
    });
  });

  $effect(() => {
    if (!linkMenu) return;
    const outside = (e: Event): void => {
      if (!(e.target instanceof Element && e.target.closest('.link-menu'))) oncloselinkmenu();
    };
    const key = (e: KeyboardEvent): void => {
      if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return;
      // Escape dismisses the menu and must not also reach the agent as an interrupt.
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); }
      oncloselinkmenu();
    };
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('keydown', key, true);
    return () => {
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('keydown', key, true);
    };
  });
</script>

{#if linkMenu}
  <!-- Pressing the menu keeps focus, and so the keyboard, where it was. -->
  <div class="link-menu" class:below={linkMenu.below} role="dialog" aria-label="Link" tabindex="-1" style:left={linkMenu.left + 'px'} style:top={linkMenu.top + 'px'} onpointerdown={(e) => { e.preventDefault(); }}>
    <span class="link-url" title={linkMenu.link.url}>{linkMenu.link.url.replace(/^https?:\/\//, '')}</span>
    {#if linkMenu.link.kind === 'web'}<a href={linkMenu.link.url} target="_blank" rel="noopener noreferrer" onclick={oncloselinkmenu}>Open in new tab</a>
    {:else}<span class="link-note" role="status">{linkMenu.note}</span>{/if}
    <button type="button" onclick={() => copyText(linkMenu?.link.url, oncloselinkmenu)}>{copied === 'done' ? 'Copied' : copied === 'failed' ? 'Copy failed' : 'Copy'}</button>
  </div>
{/if}
{#if copyNote}
  <div class="link-menu below copy-note" class:refused={copyNote.refused} role="status" onpointerdown={(e) => { e.preventDefault(); }}>
    {#if copyNote.refused}<button type="button" onclick={oncopy}>Copy {copyLabel(copyNote.text)}</button>
    {:else}<span class="link-note">Copied {copyLabel(copyNote.text)}</span>{/if}
  </div>
{/if}
{#if pasteSheet}
  <div class="paste-bar" role="dialog" aria-label="Paste">
    <button type="button" class="paste-go" onclick={onpasteclipboard}>Paste</button>
    <!-- Only for the system's own Paste. No keyboard is of use here, and `inputmode` keeps typing for the terminal. -->
    <input type="text" class="paste-input" inputmode="none" placeholder="or tap & paste here" autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck={false}
      onpaste={(e) => {
        const value = e.clipboardData?.getData('text/plain') ?? '';
        e.preventDefault();
        onclosepaste();
        if (value) onpastetext(value);
      }} />
    <button type="button" class="paste-close" aria-label="Close" onclick={onclosepaste}><CloseIcon /></button>
  </div>
{/if}
