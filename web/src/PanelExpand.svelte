<script lang="ts">
  // The side panel's full screen button, shared by the file preview and the file drawer.
  interface Props { full: boolean; onfull: (full: boolean) => void }
  let { full, onfull }: Props = $props();
  const label = $derived(full ? 'Exit full screen' : 'Full screen');
</script>

<button type="button" class="icon-btn" aria-label={label} title={full ? `${label} (Esc)` : label} onclick={() => { onfull(!full); }}>
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {#if full}<path d="M9 4v5H4"/><path d="M15 4v5h5"/><path d="M9 20v-5H4"/><path d="M15 20v-5h5"/>
    {:else}<path d="M4 9V4h5"/><path d="M20 9V4h-5"/><path d="M4 15v5h5"/><path d="M20 15v5h-5"/>{/if}
  </svg>
</button>
