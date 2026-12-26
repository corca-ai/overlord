<script lang="ts">
  // The panel over the terminal that shows a file from the host, or the terminal's
  // own text for selecting. Everything is built from data: Markdown from a tree,
  // never from HTML.
  import CloseIcon from './CloseIcon.svelte';
  import { parseMarkdown } from './markdown';
  import { wikilinkPath } from './markdown-inline';
  import type { Block, Inline, Item } from './markdown';
  import { mountMermaidDiagram, mountSvgElement, renderMathSvg } from './md-render';
  import { FIT, type Zoom } from './zoom';
  import { hasOpenModal, isCoarsePointer, onEscapeCapture } from './dom-guards';
  import { baseName, fileQuery, PREVIEW_DOC_EXT, previewScrolls, type SaveResult, type Shown } from './files';
  import { formatPickedElement, injectInspectShim, parseInspectPick } from './html-inspect';
  import { attachMarkdownInspect } from './md-inspect';
  import type { EditorHandle } from './cm-editor';
  import { draftOf, dropDraft, keepDraft } from './drafts';
  import { findPreviewerExtension, getHostCapabilities, linkedPaths, previewerFrameUrl, resolveSafeOpenPath, subscribeCapabilities, type Capabilities } from './extensions';
  import PanelExpand from './PanelExpand.svelte';
  import ExtPreviewFrame from './ExtPreviewFrame.svelte';
  import ImageView from './ImageView.svelte';
  import MdImage from './MdImage.svelte';
  import { fileSearch } from './route';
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
  let { shown, hostUrl = '', pane = '', cwd = '', active = true, vkbOpen = false, initialPreview, full = false, onfull, onclose, onsave, onreload, onopenfile, oneditor, oneditmode, onpreviewchange, onvkbopen, onrefocus }: Props = $props();
  let copied = $state(''), previewing = $state(false), draft = $state(''), savedText = $state(''), saving = $state(false), saveState = $state('');
  let etag = $state(''), conflict = $state(false), confirm = $state<'' | 'close' | 'reload'>(''), headerHidden = $state(false), iframeRestoring = $state(false);
  let editorLoading = $state(false), editorError = $state(''), inspecting = $state(false), htmlFrame = $state<HTMLIFrameElement>(), mdArticle = $state<HTMLElement>(), inspectRefocus = false, reloadNonce = $state(Date.now());
  let localEditor: EditorHandle | null = null;
  let zoom = $state.raw<Zoom>(FIT), selecting = $state(false), copyTimer: ReturnType<typeof setTimeout> | undefined, saveTimer: ReturnType<typeof setTimeout> | undefined, restoreTimer: ReturnType<typeof setTimeout> | undefined;
  let caps = $state.raw<Capabilities | null>(null), userToggledPreview = false;
  $effect(() => {
    const base = hostUrl;
    caps = null;
    if (!shown.path) return;
    let cancelled = false;
    const unsub = subscribeCapabilities(base, (next) => { if (!cancelled) caps = next; });
    void getHostCapabilities(base).then((next) => { if (!cancelled) caps = next; });
    return () => { cancelled = true; unsub(); };
  });
  const ready = $derived(shown.status === 'ready');
  const extPreviewer = $derived(ready && shown.path && shown.view !== 'image' && shown.view !== 'pdf' ? findPreviewerExtension(caps, shown.path) : null);
  const extFrameUrl = $derived(extPreviewer ? previewerFrameUrl(hostUrl, extPreviewer) : null);
  const extRendered = $derived(extFrameUrl !== null && previewing);
  const htmlSourceAllowed = $derived(shown.view === 'html' && ready && (shown.blob?.size ?? shown.text.length) <= 2 * 1024 * 1024);
  const codeViewable = $derived(ready && !!shown.path && (shown.view === 'markdown' || shown.view === 'code' || shown.view === 'text' || htmlSourceAllowed));
  const editable = $derived(codeViewable && Boolean(onsave) && !shown.locked);
  const canTogglePreview = $derived(ready && (shown.view === 'markdown' || htmlSourceAllowed || extFrameUrl !== null));
  const showCode = $derived(codeViewable && !previewing);
  const editing = $derived(editable && !previewing);
  const dirty = $derived(editable && draft !== savedText);
  // Not before the text has arrived: the place a document was left at is restored when its body mounts, which needs the text to scroll.
  const rendered = $derived(!extRendered && shown.view === 'markdown' && ready && previewing && draft ? parseMarkdown(draft) : null);
  const htmlRendered = $derived(!extRendered && shown.view === 'html' && ready && previewing);
  const canInspect = $derived(htmlRendered || rendered !== null);
  const htmlSrcdoc = $derived(htmlRendered && (dirty || !shown.tabUrl) ? injectInspectShim(draft) : '');
  const textual = $derived(ready && shown.view !== 'image' && shown.view !== 'pdf' && !htmlRendered);
  const touch = isCoarsePointer();
  let trackedSrc = '';
  $effect(() => {
    const opened = shown.src !== trackedSrc;
    if (opened) startOver();
    // While a save is on its way, its answer decides what counts as saved.
    if (ready && savedText !== shown.text && !dirty && (opened || !saving || !shown.path)) {
      draft = shown.text;
      savedText = shown.text;
      etag = shown.etag ?? '';
      // Read again while something was typed that has been undone since: the editor still has the old text.
      if (!opened && localEditor && localEditor.getValue() !== shown.text) localEditor.setValue(shown.text);
    }
    if (opened) restoreDraft();
  });
  /** Which save or refresh is waited for: that of a file left before must not hold up this one. */
  let job = 0;
  function begin(): () => void {
    const own = ++job;
    saving = true;
    return () => { if (own === job) saving = false; };
  }
  function startOver(): void {
    job++;
    saving = false;
    trackedSrc = shown.src;
    userToggledPreview = false;
    zoom = FIT;
    selecting = false;
    previewing = initialPreview ?? shown.view === 'html';
    draft = '';
    savedText = '';
    etag = shown.etag ?? '';
    saveState = '';
    editorError = '';
    conflict = false;
    confirm = '';
    inspecting = false;
    reloadNonce = Date.now();
    const savedY = shown.path ? (previewScrolls.get(`${shown.path}|${previewing ? 'p' : 'e'}`) ?? 0) : 0;
    headerHidden = savedY > 8;
    iframeRestoring = shown.view === 'html' && previewing && savedY > 0;
  }
  /** What was typed into this file before the panel showed something else. */
  function restoreDraft(): void {
    const kept = editable ? draftOf(hostUrl, shown.path) : undefined;
    if (!kept) return;
    if (kept.text === shown.text) { dropDraft(hostUrl, shown.path); return; }
    draft = kept.text;
    savedText = shown.text;
    etag = kept.etag;
    keepDraft(hostUrl, shown.path, { text: kept.text, etag: kept.etag });
    flashSaveState('Unsaved changes restored', 2500);
  }
  function edited(next: string): void {
    if (!editable) return;
    draft = next;
    if (dirty) keepDraft(hostUrl, shown.path, { text: next, etag }); else dropDraft(hostUrl, shown.path);
  }
  function discard(): void {
    confirm = '';
    if (editable) dropDraft(hostUrl, shown.path);
    clearSavedScroll();
    onclose();
  }
  $effect(() => {
    if (initialPreview === undefined && extFrameUrl !== null && !userToggledPreview && !dirty) previewing = true;
  });
  function handleExtOpenFile(reqPath: string): void {
    if (dirty) { confirm = 'close'; return; }
    const safe = resolveSafeOpenPath(reqPath, shown.path, cwd);
    if (safe) onopenfile?.(safe, previewing);
  }
  const mdImageUrl = (path: string): string => `${hostUrl}${fileQuery(pane, path)}&r=${reloadNonce}`;
  async function openResolvedFile(path: string, line = 0, fallbackCwd = false): Promise<void> {
    if (dirty) { confirm = 'close'; return; }
    const paths = linkedPaths(path, shown.path, cwd, fallbackCwd);
    if (!paths.length) { flashSaveState('Outside this project', 2000); return; }
    for (const safe of paths) {
      const found = await onopenfile?.(safe, line === 0 && PREVIEW_DOC_EXT.test(safe) ? previewing : undefined, line);
      if (found !== false) return;
    }
    flashSaveState(`Not found: ${baseName(paths[0]!)}`, 2000);
  }
  function openWikilink(target: string): void {
    void openResolvedFile(wikilinkPath(target), 0, true);
  }
  /** A Markdown link to a file of the host: opened in this panel, rendered when it is a document. */
  async function openFileLink(e: MouseEvent, path: string, line: number, fallbackCwd = false): Promise<void> {
    if (e.metaKey || e.ctrlKey || e.shiftKey || !onopenfile) return;
    e.preventDefault();
    await openResolvedFile(path, line, fallbackCwd);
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
      if (full) onfull?.(false); else requestClose();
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
  const scrollKey = (): string => (shown.path ? `${shown.path}|${previewing ? 'p' : 'e'}` : '');
  function clearSavedScroll(): void {
    if (!shown.path) return;
    previewScrolls.delete(`${shown.path}|p`);
    previewScrolls.delete(`${shown.path}|e`);
  }
  function requestClose(): void {
    if (dirty && confirm !== 'close') { confirm = 'close'; return; }
    discard();
  }
  function flashSaveState(msg: string, ms = 1400): void {
    saveState = msg;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => { saveState = ''; }, ms);
  }
  let closed = false;
  $effect(() => () => { closed = true; });
  /** An answer may come when the file has been left, or the whole panel. */
  const showing = (path: string): boolean => !closed && shown.path === path;
  function answered(path: string, content: string, result: SaveResult): void {
    if (result.ok) dropDraft(hostUrl, path, content);
    if (!showing(path)) return;
    if (!result.ok) {
      conflict = true;
      saveState = 'Changed on disk';
      return;
    }
    conflict = false; confirm = '';
    savedText = content;
    etag = result.etag;
    // Typed while the save was on its way.
    if (dirty) keepDraft(hostUrl, path, { text: draft, etag });
    flashSaveState('Saved');
  }
  async function saveDraft(force = false): Promise<void> {
    const path = shown.path;
    const content = draft;
    if (!onsave || !path || saving || (!dirty && !force)) return;
    saveState = '';
    const end = begin();
    try {
      answered(path, content, await onsave(path, content, etag || undefined, force));
    } catch (e: unknown) {
      if (showing(path)) saveState = e instanceof Error ? e.message : 'Save failed';
    } finally {
      end();
    }
  }
  function takeFresh(fresh: { text: string; etag: string }): void {
    draft = savedText = fresh.text;
    etag = fresh.etag;
    conflict = false; confirm = '';
    localEditor?.setValue(fresh.text);
    reloadNonce = Date.now();
    flashSaveState('Reloaded');
  }
  async function reloadFromDisk(): Promise<void> {
    if (!shown.path || saving) return;
    if (shown.view === 'image' || shown.view === 'pdf') await onopenfile?.(shown.path);
    else if (onreload) await reloadText(shown.path, onreload);
  }
  async function reloadText(path: string, onreload: (path: string) => Promise<{ text: string; etag: string }>): Promise<void> {
    if (dirty && !conflict && confirm !== 'reload') { confirm = 'reload'; return; }
    const before = draft;
    saveState = 'Reloading…';
    const end = begin();
    try {
      const fresh = await onreload(path);
      if (showing(path) && draft !== before) { confirm = ''; flashSaveState('Edited meanwhile, not reloaded', 2500); return; }
      dropDraft(hostUrl, path);
      if (showing(path)) takeFresh(fresh);
    } catch (e: unknown) {
      if (showing(path)) saveState = e instanceof Error ? e.message : 'Reload failed';
    } finally {
      end();
    }
  }
  function mountEditor(node: HTMLElement): { destroy: () => void } {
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
        readOnly: !editable,
        onChange: edited,
        onSave: () => { void saveDraft(); },
        onOpenWikilink: openWikilink,
      });
    }).then((created) => {
      if (!created) return;
      if (!active) { created.destroy(); return; }
      handle = created;
      localEditor = created;
      // Read again from the disk while the editor was on its way.
      if (editable && created.getValue() !== draft) created.setValue(draft);
      editorLoading = false;
      oneditor?.(created);
      const y = previewScrolls.get(scrollKey());
      const scroller = y ? node.querySelector<HTMLElement>('.cm-scroller') : null;
      if (scroller && y) {
        scroller.scrollTop = y;
        headerHidden = y > 8;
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
        localEditor = null;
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
    headerHidden = el.scrollTop > 8;
    const key = scrollKey();
    if (key) previewScrolls.set(key, el.scrollTop);
  }
  function restoreScroll(node: HTMLElement): void {
    const y = previewScrolls.get(scrollKey());
    if (y && y > 0) {
      node.scrollTop = y;
      headerHidden = y > 8;
    } else if (shown.bottom) {
      node.scrollTop = node.scrollHeight;
    }
  }
  function restoreIframeScroll(frame: EventTarget | null): void {
    if (!(frame instanceof HTMLIFrameElement)) return;
    const y = previewScrolls.get(scrollKey());
    if (!y || y <= 0) { iframeRestoring = false; return; }
    headerHidden = y > 8;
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
    flashSaveState('Copied element', 1600);
  }
  function trackScroll(node: HTMLElement): { destroy: () => void } {
    node.focus({ preventScroll: true });
    const onMessage = (e: MessageEvent): void => {
      if (!active || !htmlFrame?.contentWindow || e.source !== htmlFrame.contentWindow) return;
      const data = e.data as { overlordScroll?: unknown; overlordScrollY?: unknown; overlordScrollRestored?: unknown; overlordInspect?: unknown; overlordInspectToggle?: unknown; overlordInspectPick?: unknown } | null;
      if (!data || typeof data !== 'object') return;
      if (data.overlordScrollRestored === true) { clearTimeout(restoreTimer); iframeRestoring = false; }
      if (typeof data.overlordScroll === 'boolean') headerHidden = data.overlordScroll;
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

{#snippet inlines(nodes: Inline[])}{#each nodes as n}{#if n.t === 'text'}{n.v}{:else if n.t === 'code'}<code>{n.v}</code>{:else if n.t === 'math'}<span class="md-math-inline" class:block={n.display} use:math={{ tex: n.v, display: Boolean(n.display) }}><code>{n.v}</code></span>{:else if n.t === 'br'}<br />{:else if n.t === 'link'}<a href={n.href} target="_blank" rel="noopener noreferrer">{@render inlines(n.c)}</a>{:else if n.t === 'file'}<a href={fileHref(n.path, n.line)} title={n.path} onclick={(e) => { void openFileLink(e, n.path, n.line); }}>{@render inlines(n.c)}</a>{:else if n.t === 'image'}{@const paths = n.external || !pane ? [] : linkedPaths(n.src, shown.path, cwd, true)}{#if paths.length}<MdImage {paths} alt={n.alt} title={n.alt || n.src} srcOf={mdImageUrl} hrefOf={(path) => fileHref(path, 0)} onopen={(e, path) => { void openFileLink(e, path, 0); }} />{:else if n.external}<img class="md-img" src={n.src} alt={n.alt} loading="lazy" referrerpolicy="no-referrer" />{:else}{n.alt ? `[${n.alt}]` : '[image]'}{/if}{:else if n.t === 'wikilink'}<a class="md-wikilink" href={fileHref(wikilinkPath(n.target), 0, true)} title={wikilinkPath(n.target)} onclick={(e) => { void openFileLink(e, wikilinkPath(n.target), 0, true); }}>{n.label}</a>{:else if n.t === 'strong'}<strong>{@render inlines(n.c)}</strong>{:else if n.t === 'em'}<em>{@render inlines(n.c)}</em>{:else}<del>{@render inlines(n.c)}</del>{/if}{/each}{/snippet}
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
  <header class:hidden={(headerHidden || selecting) && !saveState}>
    <span class="file-name" title={shown.path || shown.title}>{shown.title}{#if dirty}<span class="file-dirty" aria-label="Modified"> •</span>{/if}</span>
    <span class="file-size">{saveState || shown.detail}{shown.view === 'image' && zoom.scale > 1 ? ` · ${Math.round(zoom.scale * 100)}%` : ''}</span>
  </header>
  {#if shown.status === 'loading'}<div class="file-body"><p role="status">Loading…</p></div>
  {:else if shown.status === 'failed'}<div class="file-body"><p role="alert">{shown.note}</p></div>
  {:else if extRendered && extFrameUrl}
    <div class="file-body">
      <ExtPreviewFrame src={extFrameUrl} title={shown.title} path={shown.path} content={editable ? draft : shown.text} mime={shown.mime ?? 'text/plain'} {active} oncopy={(text) => { void copy('text', text); }} onopenfile={handleExtOpenFile} />
    </div>
  {:else if shown.view === 'image'}
    <ImageView src={shown.src} title={shown.title} vector={shown.mime === 'image/svg+xml'} bind:zoom bind:selecting onnote={(note) => { flashSaveState(note, 1600); }} />
  {:else if shown.view === 'pdf'}<div class="file-body"><iframe src={shown.src} title={shown.title}></iframe></div>
  {:else if htmlRendered}
    <div class="file-body">
      {#key reloadNonce}
        {#if !dirty && shown.tabUrl}<iframe bind:this={htmlFrame} src={shown.tabUrl} title={shown.title} style:opacity={iframeRestoring ? 0 : undefined} onload={(e) => { restoreIframeScroll(e.currentTarget); if (inspecting) setInspect(true); }}></iframe>{:else}<iframe bind:this={htmlFrame} sandbox="allow-scripts" srcdoc={htmlSrcdoc} title={shown.title} onload={() => { if (inspecting) setInspect(true); }}></iframe>{/if}
      {/key}
    </div>
  {:else if rendered}<div class="file-body" use:restoreScroll onscroll={onBodyScroll}><article class="markdown" bind:this={mdArticle}>{@render blocks(rendered)}</article></div>
  {:else if showCode}
    {#key editable}
    <div class="file-body editor" role="presentation" onpointerdown={() => { if (touch && editable) onvkbopen?.(); }} use:mountEditor>
      {#if editorLoading}<p class="editor-status" role="status">Loading editor…</p>{/if}
      {#if editorError}<p class="editor-status" role="alert">{editorError}</p>{/if}
    </div>
    {/key}
  {:else}<div class="file-body" use:place onscroll={onBodyScroll}><pre>{shown.text}</pre></div>
  {/if}
  {#if conflict}
    <div class="file-banner warn" role="alert">
      <span>File changed on disk by another process.</span>
      <div class="banner-actions">
        {#if onreload}<button type="button" onclick={() => { void reloadFromDisk(); }}>Reload</button>{/if}
        <button type="button" class="danger" onclick={() => { void saveDraft(true); }}>Overwrite</button>
      </div>
    </div>
  {:else if confirm}
    <div class="file-banner warn" role="alert">
      <span>Discard unsaved changes?</span>
      <div class="banner-actions">
        <button type="button" onclick={() => { confirm = ''; }}>Keep</button>
        <button type="button" class="danger" onclick={() => { if (confirm === 'reload') void reloadFromDisk(); else discard(); }}>Discard</button>
      </div>
    </div>
  {/if}
  <footer>
    <div class="file-actions">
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
      {#if editable && onsave}
        <button type="button" class="icon-btn" class:primary={dirty} disabled={!dirty || saving} aria-label={saving ? 'Saving' : 'Save'} title={saving ? 'Saving…' : 'Save (⌘S)'} onclick={() => { void saveDraft(); }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"/><polyline points="17 21 17 13 7 13 7 21"/><polyline points="7 3 7 8 15 8"/></svg>
        </button>
      {/if}
      {#if canTogglePreview}
        <button type="button" class="icon-btn" aria-pressed={previewing} aria-label={previewing ? 'Edit' : 'Preview'} title={previewing ? 'Edit' : 'Preview'} onclick={() => { userToggledPreview = true; previewing = !previewing; if (previewing) reloadNonce = Date.now(); headerHidden = false; onpreviewchange?.(previewing); }}>
          {#if previewing}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>
          {/if}
        </button>
      {/if}
      {#if textual}
        <button type="button" class="icon-btn" aria-label="Copy all" title={copied === 'text' ? 'Copied' : 'Copy all'} onclick={() => copy('text', editable ? draft : shown.text)}>
          {#if copied === 'text'}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
          {/if}
        </button>
      {/if}
      {#if shown.path}
        <button type="button" class="icon-btn" aria-label="Copy path" title={copied === 'path' ? 'Copied path' : 'Copy path'} onclick={() => copy('path', shown.path)}>
          {#if copied === 'path'}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>
          {:else}
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
          {/if}
        </button>
      {/if}
      {#if shown.path && (onreload || ((shown.view === 'image' || shown.view === 'pdf') && onopenfile))}
        <button type="button" class="icon-btn" disabled={saving} aria-label="Refresh" title="Refresh" onclick={() => { void reloadFromDisk(); }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>
        </button>
      {/if}
      {#if shown.src && !editable}
        <a class="icon-btn" href={shown.fresh ?? shown.src} download={shown.title} aria-label="Save" title="Save">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
        </a>
      {/if}
    </div>
    {#if onfull}<PanelExpand {full} {onfull} />{/if}
    <button type="button" class="icon-btn file-close" aria-label="Close" title="Close (Esc)" onclick={requestClose}><CloseIcon /></button>
  </footer>
</div>
