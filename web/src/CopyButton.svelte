<script lang="ts">
  // Copies a text, and shows for a moment that it did.
  interface Props { label: string; icon: 'text' | 'path'; text: () => string }
  let { label, icon, text }: Props = $props();
  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(text());
    } catch {
      return; // The browser does not allow it.
    }
    copied = true;
    clearTimeout(timer);
    timer = setTimeout(() => { copied = false; }, 1500);
  }
  $effect(() => () => { clearTimeout(timer); });
</script>

<button type="button" class="icon-btn" aria-label={label} title={copied ? 'Copied' : label} onclick={() => { void copy(); }}>
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={copied ? 2.1 : 1.8} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {#if copied}<polyline points="20 6 9 17 4 12"/>
    {:else if icon === 'text'}<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>
    {:else}<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>{/if}
  </svg>
</button>
