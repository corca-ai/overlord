<script lang="ts">
  // An image of a Markdown document that is a file of the host. `paths` are the files it may
  // name, likeliest first: when one does not load, the next is shown and linked instead.
  interface Props {
    paths: string[];
    alt: string;
    title: string;
    srcOf: (path: string) => string;
    hrefOf: (path: string) => string | undefined;
    onopen: (e: MouseEvent, path: string) => void;
  }
  let { paths, alt, title, srcOf, hrefOf, onopen }: Props = $props();
  let missed = $derived.by(() => { void paths; return 0; });
  const path = $derived(paths[missed]!);
</script>

<!-- `crossorigin` makes the browser name this page's origin: a peer host refuses a cross-origin request without it. -->
<a class="md-img-link" href={hrefOf(path)} {title} onclick={(e) => { onopen(e, path); }}><img class="md-img" crossorigin="anonymous" src={srcOf(path)} {alt} loading="lazy" onerror={() => { if (missed < paths.length - 1) missed += 1; }} /></a>
