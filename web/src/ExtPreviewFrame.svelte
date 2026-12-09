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
  let frameReady = $state(false);
  let frameHeight = $state(0);

  function postInit(): void {
    try {
      frame?.contentWindow?.postMessage({ type: 'init', path, content, mime }, '*');
    } catch {
      /* ignore detached frame */
    }
  }

  $effect(() => {
    void src;
    frameReady = false;
    frameHeight = 0;
  });

  $effect(() => {
    void path;
    void content;
    void mime;
    if (frameReady) postInit();
  });

  $effect(() => {
    const onMessage = (e: MessageEvent): void => {
      if (!frame?.contentWindow || e.source !== frame.contentWindow) return;
      const msg = parsePreviewerMessage(e.data);
      if (!msg) return;
      if (msg.type === 'ready') {
        frameReady = true;
        postInit();
      } else if (msg.type === 'copy') {
        if (active) oncopy?.(msg.text);
      } else if (msg.type === 'open-file') {
        if (active) onopenfile?.(msg.path);
      } else if (msg.type === 'resize') {
        frameHeight = Math.round(msg.height);
      }
    };
    window.addEventListener('message', onMessage);
    return () => {
      window.removeEventListener('message', onMessage);
    };
  });
</script>

<iframe
  bind:this={frame}
  {src}
  {title}
  sandbox="allow-scripts"
  class="ext-preview-frame"
  style:min-height={frameHeight > 0 ? `${frameHeight}px` : undefined}
></iframe>

<style>
  .ext-preview-frame {
    width: 100%;
    height: 100%;
    border: 0;
    display: block;
    background: transparent;
  }
</style>
