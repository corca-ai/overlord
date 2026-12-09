<script lang="ts">
  import { parsePreviewerMessage } from './extensions';

  interface Props {
    src: string;
    title: string;
    path: string;
    content: string;
    mime: string;
    active?: boolean;
    oncopy?: ((text: string) => void) | undefined;
    onopenfile?: ((path: string) => void) | undefined;
  }

  let { src, title, path, content, mime, active = true, oncopy, onopenfile }: Props = $props();
  let frame = $state<HTMLIFrameElement>();
  let readySeq = $state(0);
  let frameHeight = $state(0);
  let timedOut = $state(false);

  function postInit(): void {
    try {
      frame?.contentWindow?.postMessage({ type: 'init', path, content, mime }, '*');
    } catch {
      /* ignore detached frame */
    }
  }

  $effect(() => {
    void src;
    readySeq = 0;
    frameHeight = 0;
    timedOut = false;
    const timer = setTimeout(() => {
      if (readySeq === 0) timedOut = true;
    }, 5000);
    return () => {
      clearTimeout(timer);
    };
  });

  $effect(() => {
    void path;
    void content;
    void mime;
    if (readySeq > 0) postInit();
  });

  function handleMessage(msg: NonNullable<ReturnType<typeof parsePreviewerMessage>>): void {
    switch (msg.type) {
      case 'ready':
        timedOut = false;
        readySeq++;
        break;
      case 'copy':
        if (active) oncopy?.(msg.text);
        break;
      case 'open-file':
        if (active && (navigator.userActivation?.isActive ?? true)) onopenfile?.(msg.path);
        break;
      case 'resize':
        frameHeight = Math.round(msg.height);
        break;
    }
  }

  $effect(() => {
    const onMessage = (e: MessageEvent): void => {
      if (!frame?.contentWindow || e.source !== frame.contentWindow) return;
      const msg = parsePreviewerMessage(e.data);
      if (msg) handleMessage(msg);
    };
    window.addEventListener('message', onMessage);
    return () => {
      window.removeEventListener('message', onMessage);
    };
  });
</script>

{#if timedOut && readySeq === 0}
  <p class="ext-preview-status" role="alert">Previewer extension did not respond. Switch to Edit or check Settings.</p>
{/if}
{#key src}
  <iframe
    bind:this={frame}
    {src}
    {title}
    sandbox="allow-scripts"
    class="ext-preview-frame"
    style:min-height={frameHeight > 0 ? `${frameHeight}px` : undefined}
  ></iframe>
{/key}

<style>
  .ext-preview-frame {
    width: 100%;
    height: 100%;
    border: 0;
    display: block;
    background: transparent;
  }
  .ext-preview-status {
    margin: 0;
    padding: 8px 12px;
    font-size: 12px;
    color: var(--dim);
  }
</style>
