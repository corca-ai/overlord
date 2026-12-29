<script lang="ts">
  // The panel over the terminal that shows a file from the host, or the terminal's
  // own text for selecting. Everything is built from data: Markdown from a tree,
  // never from HTML.
  import { onDestroy } from 'svelte';
  import CopyButton from './CopyButton.svelte';
  import { parseMarkdown } from './markdown';
  import { wikilinkPath } from './markdown-inline';
  import type { Block, Inline, Item } from './markdown';
  import { mountMermaidDiagram, mountSvgElement, renderMathSvg } from './md-render';
  import { FIT, type Zoom } from './zoom';
  import { hasOpenModal, isCoarsePointer, onEscapeCapture } from './dom-guards';
  import { baseName, fileQuery, PREVIEW_DOC_EXT, previewScrolls, type SaveResult, type Shown } from './files';
  import { formatPickedElement, injectInspectShim, parseInspectPick } from './html-inspect';
  import { attachMarkdownInspect } from './md-inspect';
  import type { EditorHandle, Place } from './cm-editor';
  import { FileEdit } from './file-edit.svelte.ts';
  import { findPreviewerExtension, getHostCapabilities, linkedPaths, previewerFrameUrl, resolveSafeOpenPath, subscribeCapabilities, type Capabilities } from './extensions';
  import PanelBar from './PanelBar.svelte';
  import ExtPreviewFrame from './ExtPreviewFrame.svelte';
  import ImageView from './ImageView.svelte';
  import FilePath from './FilePath.svelte';
  import { drawerMemory } from './drawer-memory';
  import { parentDir, placeOf } from './file-drawer';
  import MdImage from './MdImage.svelte';
  import { fileSearch, type DrawerRoute } from './route';
  interface Props {
    shown: Shown;
    hostUrl?: string;
    pane?: string;
    cwd?: string;
    active?: boolean;
    vkbOpen?: boolean;
    initialPreview?: boolean | undefined;
    full?: boolean;
    /** Given only where the panel shares the window, so it has room to grow into. */
    onfull?: ((full: boolean) => void) | undefined;
    onclose: () => void;
    /** Leaves the file for a folder of the project. */
    onbrowse?: ((dir: string, tab?: DrawerRoute['tab']) => void) | undefined;
    onsave?: (path: string, content: string, expectedEtag?: string, force?: boolean) => Promise<SaveResult>;
    onreload?: (path: string) => Promise<{ text: string; etag: string }>;
    /** Resolves `false` when the host has no such file; the panel then says so. */
    onopenfile?: (path: string, startPreview?: boolean, line?: number) => void | Promise<boolean>;
    oneditor?: (handle: EditorHandle | null) => void;
    oneditmode?: (active: boolean) => void;
    onpreviewchange?: (previewing: boolean) => void;
    onvkbopen?: (() => void) | undefined;
    onrefocus?: (() => void) | undefined;
  }
  let { shown, hostUrl = '', pane = '', cwd = '', active = true, vkbOpen = false, initialPreview, full = false, onfull, onclose, onbrowse, onsave, onreload, onopenfile, oneditor, oneditmode, onpreviewchange, onvkbopen, onrefocus }: Props = $props();
  let copied = $state(''), iframeRestoring = $state(false);
  let editorLoading = $state(false), editorError = $state(''), inspecting = $state(false), htmlFrame = $state<HTMLIFrameElement>(), mdArticle = $state<HTMLElement>(), inspectRefocus = false;
  let localEditor: EditorHandle | null = null;
  let zoom = $state.raw<Zoom>(FIT), selecting = $state(false), copyTimer: ReturnType<typeof setTimeout> | undefined, restoreTimer: ReturnType<typeof setTimeout> | undefined;
  let caps = $state.raw<Capabilities | null>(null);
  $effect(() => {
    const base = hostUrl;
    caps = null;
    if (!shown.path) return;
    let cancelled = false;
    const unsub = subscribeCapabilities(base, (next) => { if (!cancelled) caps = next; });
    void getHostCapabilities(base).then((next) => { if (!cancelled) caps = next; });
    return () => { cancelled = true; unsub(); };
  });
  const touch = isCoarsePointer();
  const file = new FileEdit({
    shown: () => shown,
    host: () => hostUrl,
    touch,
    preview: () => initialPreview,
    drawn: (): boolean => extFrameUrl !== null,
    save: () => onsave,
    reload: () => onreload,
    reopen: (path) => onopenfile?.(path),
    close: () => { clearSavedScroll(); onclose(); },
  });
  onDestroy(() => { file.destroy(); });
  const { ready, previewing, editable, showCode, readingCode, editing, otherView, dirty, draft } = $derived(file);
  const extPreviewer = $derived(ready && shown.path && shown.view !== 'image' && shown.view !== 'pdf' ? findPreviewerExtension(caps, shown.path) : null);
  const extFrameUrl = $derived(extPreviewer ? previewerFrameUrl(hostUrl, extPreviewer) : null);
  const extRendered = $derived(extFrameUrl !== null && previewing);
  // Not before the text has arrived: the place a document was left at is restored when its body mounts, which needs the text to scroll.
  const rendered = $derived(!extRendered && shown.view === 'markdown' && ready && previewing && draft ? parseMarkdown(draft) : null);
  const htmlRendered = $derived(!extRendered && shown.view === 'html' && ready && previewing);
  const canInspect = $derived(htmlRendered || rendered !== null);
  const htmlSrcdoc = $derived(htmlRendered && (dirty || !shown.tabUrl) ? injectInspectShim(draft) : '');
  const textual = $derived(ready && shown.view !== 'image' && shown.view !== 'pdf' && !htmlRendered);
  $effect(() => {
    if (!file.follow()) return;
    zoom = FIT;
    selecting = inspecting = false;
    editorError = '';
    const savedY = shown.path ? (previewScrolls.get(`${shown.path}|${file.previewing ? 'p' : 'e'}`) ?? 0) : 0;
    iframeRestoring = shown.view === 'html' && file.previewing && savedY > 0;
  });
  $effect(() => { file.preferDrawn(); });
  function handleExtOpenFile(reqPath: string): void {
    file.leave(() => {
      const safe = resolveSafeOpenPath(reqPath, shown.path, cwd);
      if (safe) onopenfile?.(safe, previewing);
    });
  }
  /** To the folder the file lies in, or to the changes. */
  function toList(tab: DrawerRoute['tab']): void {
    file.leave(() => onbrowse?.(tab === 'files' ? parentDir(placeOf(cwd, shown.path).dir) : '', tab));
  }
  const mdImageUrl = (path: string): string => `${hostUrl}${fileQuery(pane, path)}&r=${file.revision}`;
  function openResolvedFile(path: string, line = 0, fallbackCwd = false): void {
    file.leave(() => { void openFirst(path, line, fallbackCwd); });
  }
  async function openFirst(path: string, line: number, fallbackCwd: boolean): Promise<void> {
    const paths = linkedPaths(path, shown.path, cwd, fallbackCwd);
    if (!paths.length) { file.say('Outside this project', 2000); return; }
    for (const safe of paths) {
      const found = await onopenfile?.(safe, line === 0 && PREVIEW_DOC_EXT.test(safe) ? previewing : undefined, line);
      if (found !== false) return;
    }
    file.say(`Not found: ${baseName(paths[0]!)}`, 2000);
  }
  function openWikilink(target: string): void {
    openResolvedFile(wikilinkPath(target), 0, true);
  }
  /** A Markdown link to a file of the host: opened in this panel, rendered when it is a document. */
  function openFileLink(e: MouseEvent, path: string, line: number, fallbackCwd = false): void {
    if (e.metaKey || e.ctrlKey || e.shiftKey || !onopenfile) return;
    e.preventDefault();
    openResolvedFile(path, line, fallbackCwd);
  }
  function setInspect(next: boolean, fromTerminal = false): void {
    if (!canInspect) { inspecting = false; return; }
    if (next) inspectRefocus = fromTerminal || document.activeElement?.id === 'terminal-input';
    inspecting = next;
    if (htmlRendered) {
      try { htmlFrame?.contentWindow?.postMessage({ overlordInspect: next }, '*'); } catch { /* ignore */ }
    }
  }
  $effect(() => { if (!canInspect) inspecting = false; });
  $effect(() => {
    if (!inspecting || !rendered || !mdArticle) return;
    return attachMarkdownInspect(mdArticle, (pick) => { handleInspectPick(pick); });
  });
  $effect(() => { oneditmode?.(editing); return () => { oneditmode?.(false); }; });
  $effect(() => {
    const stopEsc = onEscapeCapture((e) => {
      if (!active || hasOpenModal()) return;
      if (inspecting) {
        e.preventDefault();
        e.stopPropagation();
        setInspect(false);
        return;
      }
      if (selecting) {
        e.preventDefault();
        e.stopPropagation();
        selecting = false;
        return;
      }
      if (document.activeElement?.id === 'terminal-input' || document.activeElement?.closest('.cm-search')) return;
      e.preventDefault();
      e.stopPropagation();
      if (full) onfull?.(false); else file.requestClose();
    });
    const onInspectKey = (e: KeyboardEvent): void => {
      if (!active || !canInspect) return;
      if (e.metaKey && e.shiftKey && !e.ctrlKey && !e.altKey && e.key.toLowerCase() === 'i') {
        e.preventDefault();
        e.stopPropagation();
        setInspect(!inspecting, document.activeElement?.id === 'terminal-input');
      }
    };
    document.addEventListener('keydown', onInspectKey, true);
    return () => {
      stopEsc();
      document.removeEventListener('keydown', onInspectKey, true);
    };
  });
  /** The address of a linked file beside the one shown: the same page with another `?file=`, so the link also opens in a tab of its own. */
  const fileHref = (path: string, line: number, fallbackCwd = false): string | undefined => {
    const safe = linkedPaths(path, shown.path, cwd, fallbackCwd)[0];
    return safe ? `?${fileSearch({ path: safe, line, preview: line === 0 && PREVIEW_DOC_EXT.test(safe) })}` : undefined;
  };
  const scrollKey = (): string => (shown.path ? `${shown.path}|${showCode ? 'e' : 'p'}` : '');
  function clearSavedScroll(): void {
    if (!shown.path) return;
    previewScrolls.delete(`${shown.path}|p`);
    previewScrolls.delete(`${shown.path}|e`);
  }
  /** Where the editor of a file was when it was last switched between reading and editing. */
  let leftAt: { src: string; place: Place } | null = null;
  function mountEditor(node: HTMLElement): { destroy: () => void } {
    const place = leftAt?.src === shown.src ? leftAt.place : undefined;
    let active = true;
    let handle: EditorHandle | null = null;
    editorLoading = true; editorError = '';
    void import('./cm-editor').then((mod) => {
      if (!active) return;
      return mod.createCodeEditor({
        parent: node,
        doc: draft,
        path: shown.path,
        wrap: true,
        touch,
        line: shown.line,
        place,
        readOnly: !editing,
        onChange: file.edited,
        onSave: () => { void file.save(); },
        onOpenWikilink: openWikilink,
      });
    }).then((created) => {
      if (!created) return;
      if (!active) { created.destroy(); return; }
      handle = created;
      localEditor = file.editor = created;
      // Read again from the disk while the editor was on its way.
      if (editable && created.getValue() !== draft) created.setValue(draft);
      editorLoading = false;
      // What is typed beside code that is only read is for the terminal.
      if (!readingCode) oneditor?.(created);
      const y = place ? 0 : previewScrolls.get(scrollKey());
      const scroller = y ? node.querySelector<HTMLElement>('.cm-scroller') : null;
      if (scroller && y) {
        scroller.scrollTop = y;
      }
      if (editable && !touch) created.focus();
    }).catch((e: unknown) => {
      if (!active) return;
      editorLoading = false;
      editorError = e instanceof Error ? e.message : 'Failed to load editor';
    });
    return {
      destroy() {
        active = false;
        editorLoading = false;
        localEditor = file.editor = null;
        oneditor?.(null);
        handle?.destroy();
        handle = null;
      },
    };
  }
  async function copy(what: string, value: string): Promise<void> {
    let ok = true;
    try { await navigator.clipboard.writeText(value); } catch { ok = false; }
    copied = ok ? what : 'failed'; clearTimeout(copyTimer); copyTimer = setTimeout(() => { copied = ''; }, ok ? 900 : 2000);
  }
  function onBodyScroll(e: Event): void {
    const el = e.target;
    if (!(el instanceof HTMLElement)) return;
    const key = scrollKey();
    if (key) previewScrolls.set(key, el.scrollTop);
  }
  function restoreScroll(node: HTMLElement): void {
    const y = previewScrolls.get(scrollKey());
    if (y && y > 0) {
      node.scrollTop = y;
    } else if (shown.bottom) {
      node.scrollTop = node.scrollHeight;
    }
  }
  function restoreIframeScroll(frame: EventTarget | null): void {
    if (!(frame instanceof HTMLIFrameElement)) return;
    const y = previewScrolls.get(scrollKey());
    if (!y || y <= 0) { iframeRestoring = false; return; }
    clearTimeout(restoreTimer);
    restoreTimer = setTimeout(() => { iframeRestoring = false; }, 250);
    try {
      frame.contentWindow?.postMessage({ overlordRestoreScroll: y }, '*');
    } catch {
      iframeRestoring = false;
    }
  }
  function handleInspectPick(raw: unknown): void {
    const pick = parseInspectPick(raw);
    if (!pick) return;
    inspecting = false;
    const formatted = formatPickedElement(shown.path, cwd, shown.title, pick);
    window.focus();
    if (inspectRefocus) { inspectRefocus = false; onrefocus?.(); }
    void copy('inspect', formatted);
    file.say('Copied element', 1600);
  }
  function trackScroll(node: HTMLElement): { destroy: () => void } {
    node.focus({ preventScroll: true });
    const onMessage = (e: MessageEvent): void => {
      if (!active || !htmlFrame?.contentWindow || e.source !== htmlFrame.contentWindow) return;
      const data = e.data as { overlordScrollY?: unknown; overlordScrollRestored?: unknown; overlordInspect?: unknown; overlordInspectToggle?: unknown; overlordInspectPick?: unknown } | null;
      if (!data || typeof data !== 'object') return;
      if (data.overlordScrollRestored === true) { clearTimeout(restoreTimer); iframeRestoring = false; }
      if (typeof data.overlordScrollY === 'number') {
        const key = scrollKey();
        if (key) previewScrolls.set(key, data.overlordScrollY);
      }
      if (data.overlordInspectToggle === true && htmlRendered) setInspect(!inspecting);
      if (data.overlordInspect === false) inspecting = false;
      handleInspectPick(data.overlordInspectPick);
    };
    node.addEventListener('scroll', onBodyScroll, { capture: true, passive: true });
    window.addEventListener('message', onMessage);
    return {
      destroy() {
        clearTimeout(restoreTimer);
        node.removeEventListener('scroll', onBodyScroll, true);
        window.removeEventListener('message', onMessage);
      },
    };
  }
  function mermaid(node: HTMLElement, source: string): { update: (next: string) => void; destroy: () => void } {
    let cleanup: (() => void) | null = null, seq = 0;
    const render = (src: string): void => {
      cleanup?.(); cleanup = null;
      const token = ++seq;
      void mountMermaidDiagram(node, src).then((dispose) => {
        if (token !== seq) { dispose(); return; }
        cleanup = dispose;
      }).catch(() => undefined);
    };
    render(source);
    return { update: render, destroy() { seq++; cleanup?.(); cleanup = null; } };
  }
  function math(node: HTMLElement, params: { tex: string; display: boolean }): { update: (next: { tex: string; display: boolean }) => void; destroy: () => void } {
    let seq = 0;
    const render = (p: { tex: string; display: boolean }): void => {
      const token = ++seq;
      void renderMathSvg(p.tex, p.display).then((svg) => {
        if (token === seq) mountSvgElement(node, svg);
      }).catch(() => undefined);
    };
    render(params);
    return { update: render, destroy() { seq++; } };
  }
  function place(node: HTMLElement): void {
    restoreScroll(node);
  }
</script>

{#snippet inlines(nodes: Inline[])}{#each nodes as n}{#if n.t === 'text'}{n.v}{:else if n.t === 'code'}<code>{n.v}</code>{:else if n.t === 'math'}<span class="md-math-inline" class:block={n.display} use:math={{ tex: n.v, display: Boolean(n.display) }}><code>{n.v}</code></span>{:else if n.t === 'br'}<br />{:else if n.t === 'link'}<a href={n.href} target="_blank" rel="noopener noreferrer">{@render inlines(n.c)}</a>{:else if n.t === 'file'}<a href={fileHref(n.path, n.line)} title={n.path} onclick={(e) => { openFileLink(e, n.path, n.line); }}>{@render inlines(n.c)}</a>{:else if n.t === 'image'}{@const paths = n.external || !pane ? [] : linkedPaths(n.src, shown.path, cwd, true)}{#if paths.length}<MdImage {paths} alt={n.alt} title={n.alt || n.src} srcOf={mdImageUrl} hrefOf={(path) => fileHref(path, 0)} onopen={(e, path) => { openFileLink(e, path, 0); }} />{:else if n.external}<img class="md-img" src={n.src} alt={n.alt} loading="lazy" referrerpolicy="no-referrer" />{:else}{n.alt ? `[${n.alt}]` : '[image]'}{/if}{:else if n.t === 'wikilink'}<a class="md-wikilink" href={fileHref(wikilinkPath(n.target), 0, true)} title={wikilinkPath(n.target)} onclick={(e) => { openFileLink(e, wikilinkPath(n.target), 0, true); }}>{n.label}</a>{:else if n.t === 'strong'}<strong>{@render inlines(n.c)}</strong>{:else if n.t === 'em'}<em>{@render inlines(n.c)}</em>{:else}<del>{@render inlines(n.c)}</del>{/if}{/each}{/snippet}
{#snippet items(list: Item[])}{#each list as item}<li class:task={item.checked !== null}>{#if item.checked !== null}<input type="checkbox" checked={item.checked} disabled />{/if}{@render blocks(item.c)}</li>{/each}{/snippet}
{#snippet blocks(list: Block[])}{#each list as b}
  {#if b.t === 'heading'}<svelte:element this={'h' + b.level}>{@render inlines(b.c)}</svelte:element>
  {:else if b.t === 'p'}<p>{@render inlines(b.c)}</p>
  {:else if b.t === 'math'}<div class="md-math-block" use:math={{ tex: b.v, display: true }}><code>{b.v}</code></div>
  {:else if b.t === 'code' && b.lang.toLowerCase() === 'mermaid'}<div class="md-mermaid" use:mermaid={b.v}><pre><code>{b.v}</code></pre></div>
  {:else if b.t === 'code'}<pre><code>{b.v}</code></pre>
  {:else if b.t === 'hr'}<hr />
  {:else if b.t === 'quote'}<blockquote>{@render blocks(b.c)}</blockquote>
  {:else if b.t === 'list'}{#if b.ordered}<ol start={b.start}>{@render items(b.items)}</ol>{:else}<ul>{@render items(b.items)}</ul>{/if}
  {:else}<div class="table"><table><thead><tr>{#each b.head as cell, i}<th style:text-align={b.align[i] || null}>{@render inlines(cell)}</th>{/each}</tr></thead>
    <tbody>{#each b.rows as row}<tr>{#each row as cell, i}<td style:text-align={b.align[i] || null}>{@render inlines(cell)}</td>{/each}</tr>{/each}</tbody></table></div>
  {/if}
{/each}{/snippet}

<div class="file-preview" class:vkb-shown={vkbOpen} role="dialog" aria-label={shown.title} tabindex="-1" use:trackScroll>
  {#if shown.status === 'loading'}<div class="file-body"><p role="status">Loading…</p></div>
  {:else if shown.status === 'failed'}<div class="file-body"><p role="alert">{shown.note}</p></div>
  {:else if extRendered && extFrameUrl}
    <div class="file-body">
      <ExtPreviewFrame src={extFrameUrl} title={shown.title} path={shown.path} content={editable ? draft : shown.text} mime={shown.mime ?? 'text/plain'} {active} oncopy={(text) => { void copy('text', text); }} onopenfile={handleExtOpenFile} />
    </div>
  {:else if shown.view === 'image'}
    <ImageView src={shown.src} title={shown.title} vector={shown.mime === 'image/svg+xml'} bind:zoom bind:selecting onnote={(note) => { file.say(note, 1600); }} />
  {:else if shown.view === 'pdf'}<div class="file-body"><iframe src={shown.src} title={shown.title}></iframe></div>
  {:else if htmlRendered}
    <div class="file-body">
      {#key file.revision}
        {#if !dirty && shown.tabUrl}<iframe bind:this={htmlFrame} src={shown.tabUrl} title={shown.title} style:opacity={iframeRestoring ? 0 : undefined} onload={(e) => { restoreIframeScroll(e.currentTarget); if (inspecting) setInspect(true); }}></iframe>{:else}<iframe bind:this={htmlFrame} sandbox="allow-scripts" srcdoc={htmlSrcdoc} title={shown.title} onload={() => { if (inspecting) setInspect(true); }}></iframe>{/if}
      {/key}
    </div>
  {:else if rendered}<div class="file-body" use:restoreScroll onscroll={onBodyScroll}><article class="markdown" bind:this={mdArticle}>{@render blocks(rendered)}</article></div>
  {:else if showCode}
    {#key editing}
    <div class="file-body editor" role="presentation" onpointerdown={() => { if (touch && editing) onvkbopen?.(); }} use:mountEditor>
      {#if editorLoading}<p class="editor-status" role="status">Loading editor…</p>{/if}
      {#if editorError}<p class="editor-status" role="alert">{editorError}</p>{/if}
    </div>
    {/key}
  {:else}<div class="file-body" use:place onscroll={onBodyScroll}><pre>{shown.text}</pre></div>
  {/if}
  {#if file.conflict}
    <div class="file-banner warn" role="alert">
      <span>File changed on disk by another process.</span>
      <div class="banner-actions">
        {#if onreload}<button type="button" onclick={() => { void file.reload(); }}>Reload</button>{/if}
        <button type="button" class="danger" onclick={() => { void file.save(true); }}>Overwrite</button>
      </div>
    </div>
  {:else if file.confirm}
    <div class="file-banner warn" role="alert">
      <span>Discard unsaved changes?</span>
      <div class="banner-actions">
        <button type="button" onclick={() => { file.confirm = ''; }}>Keep</button>
        <button type="button" class="danger" onclick={() => { file.confirmed(); }}>Discard</button>
      </div>
    </div>
  {/if}
  <PanelBar tab="files" ontab={onbrowse && shown.path ? toList : undefined} changes={pane ? drawerMemory(hostUrl, pane).changes : 0} {full} {onfull} onclose={() => { file.requestClose(); }}>
    {#snippet path()}
      <FilePath path={shown.path} title={shown.title} {cwd} url={hostUrl} {pane} {dirty}
        note={(file.note || shown.detail) + (shown.view === 'image' && zoom.scale > 1 ? ` · ${Math.round(zoom.scale * 100)}%` : '')}
        onbrowse={onbrowse && ((dir) => { file.leave(() => onbrowse(dir)); })} onopen={(path) => { file.leave(() => { void onopenfile?.(path); }); }}
        refreshing={file.saving} onrefresh={shown.path && (onreload || ((shown.view === 'image' || shown.view === 'pdf') && onopenfile)) ? () => { void file.reload(); } : undefined} />
    {/snippet}
    {#snippet actions()}
      {#if otherView}
        <button type="button" class="icon-btn" aria-pressed={previewing} aria-label={otherView} title={otherView} onclick={() => { if (localEditor) leftAt = { src: shown.src, place: localEditor.place() }; file.toggleView(); onpreviewchange?.(file.previewing); }}>
          {#if previewing}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>
          {/if}
        </button>
      {/if}
      {#if editable && onsave && (dirty || editing)}
        <button type="button" class="icon-btn" class:primary={dirty} disabled={!dirty || file.saving} aria-label={file.saving ? 'Saving' : 'Save'} title={file.saving ? 'Saving…' : 'Save (⌘S)'} onclick={() => { void file.save(); }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"/><polyline points="17 21 17 13 7 13 7 21"/><polyline points="7 3 7 8 15 8"/></svg>
        </button>
      {/if}
      {#if canInspect}
        <button type="button" class="icon-btn" class:active={inspecting} aria-pressed={inspecting} aria-label="Select element" title="Select element (⌘⇧I)" onclick={() => { setInspect(!inspecting); }}>
          {#if copied === 'inspect'}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 11V6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v5"/><path d="M4 15v3a2 2 0 0 0 2 2h4"/><path d="m13 13 7 3-3 1.5L15.5 21Z"/></svg>
          {/if}
        </button>
      {/if}
      {#if ready && shown.view === 'image'}
        <button type="button" class="icon-btn" class:active={selecting} aria-pressed={selecting} aria-label="Copy an area" title="Copy an area" onclick={() => { selecting = !selecting; }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M2 6h14a2 2 0 0 1 2 2v14"/></svg>
        </button>
      {/if}
      {#if textual}<CopyButton label="Copy all" icon="text" text={() => (editable ? draft : shown.text)} />{/if}
      {#if shown.src && !editable}
        <a class="icon-btn" href={shown.fresh ?? shown.src} download={shown.title} aria-label="Download" title="Download">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
        </a>
      {/if}
      {#if shown.path}<CopyButton label="Copy path" icon="path" text={() => shown.path} />{/if}
    {/snippet}
  </PanelBar>
</div>
