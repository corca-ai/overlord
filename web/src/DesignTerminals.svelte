<script lang="ts">
  import { onMount } from 'svelte';
  import claude from './recordings/claude.ans?raw';
  import codex from './recordings/codex.ans?raw';
  import { createView, type SnapshotView } from './terminal';

  let claudeBox: HTMLDivElement;
  let claudeRoot: HTMLDivElement;
  let claudeCanvas: HTMLCanvasElement;
  let codexBox: HTMLDivElement;
  let codexRoot: HTMLDivElement;
  let codexCanvas: HTMLCanvasElement;

  onMount(() => {
    const views: SnapshotView[] = [];
    for (const [text, box, root, canvas] of [
      [claude, claudeBox, claudeRoot, claudeCanvas],
      [codex, codexBox, codexRoot, codexCanvas],
    ] as const) {
      const view = createView(box, root, canvas);
      views.push(view);
      view.render({ pane: 'atlas', text, width: 100, height: text.split('\n').length, mouse: false, mode: '' }, false);
    }
    return () => views.forEach((view) => view.dispose());
  });
</script>

<h3>Claude Code · anonymized capture</h3>
<div class="sample" bind:this={claudeBox}><div class="root" bind:this={claudeRoot}><canvas bind:this={claudeCanvas}></canvas></div></div>
<h3>Codex · anonymized capture</h3>
<div class="sample" bind:this={codexBox}><div class="root" bind:this={codexRoot}><canvas bind:this={codexCanvas}></canvas></div></div>

<style>
  .sample { height: 360px; overflow: auto; background: var(--termbg); }
  .root { position: relative; }
  canvas { position: absolute; }
</style>
