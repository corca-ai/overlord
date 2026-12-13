<script lang="ts">
  // A file of a host on a page of its own, for an address that names no terminal:
  // `/f/<host>?file=<absolute path>`. Read-only; the previewer is the one terminals use.
  import Preview from './Preview.svelte';
  import { api, errorMessage } from './protocol';
  import { httpFileError } from './detail-logic';
  import { baseName, fileQuery, fileSize, opensInTab, parseFileInfo, shownType, viewOf, type Shown } from './files';
  import type { FileRoute } from './route';
  interface Props { url: string; file: FileRoute; onopen: (file: FileRoute) => void; onpreview: (previewing: boolean) => void; onclose: () => void }
  let { url, file, onopen, onpreview, onclose }: Props = $props();
  const loading = (path: string, line: number): Shown => ({ title: baseName(path), detail: '', path, view: 'text', status: 'loading', note: '', src: '', blob: null, text: '', line, tab: false, bottom: false });
  let shown = $state.raw<Shown>(loading('', 0));
  async function load(path: string, line: number, signal: AbortSignal): Promise<void> {
    shown = loading(path, line);
    try {
      const info = parseFileInfo(await api(url, fileQuery('', path, true), { signal }));
      if (!info) throw new Error('No such file, or not one this host shows');
      if (!info.previewable) throw new Error(`Too large to preview (${fileSize(info.size)})`);
      const response = await fetch(url + fileQuery('', info.path), { signal });
      if (!response.ok) throw new Error(httpFileError(response.status));
      const bytes = await response.arrayBuffer(), blob = new Blob([bytes], { type: shownType(info) });
      const text = info.kind === 'text' ? new TextDecoder().decode(bytes) : '';
      if (signal.aborted) return;
      shown = { ...shown, detail: fileSize(info.size), path: info.path, mime: info.mime, view: viewOf(info), tab: opensInTab(info), status: 'ready', src: URL.createObjectURL(blob), blob, text };
    } catch (e) {
      if (!signal.aborted) shown = { ...shown, status: 'failed', note: errorMessage(e) };
    }
  }
  $effect(() => {
    const request = new AbortController();
    void load(file.path, file.line, request.signal);
    return () => { request.abort(); if (shown.src) URL.revokeObjectURL(shown.src); };
  });
</script>

<div class="file-page"><Preview {shown} hostUrl={url} initialPreview={file.preview || undefined} onopenfile={(path, preview, line) => { onopen({ path, line: line ?? 0, preview: preview === true }); }} onpreviewchange={onpreview} {onclose} /></div>

<style>
  .file-page { position:fixed; inset:0; z-index:60; background:var(--termbg); }
</style>
