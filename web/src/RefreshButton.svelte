<script lang="ts">
  // Reads again what the side panel shows; it stands beside the path wherever there is one.
  interface Props { disabled?: boolean; onclick: () => void }
  let { disabled = false, onclick }: Props = $props();
</script>

<button type="button" class="icon-btn" {disabled} aria-label="Refresh" title="Refresh" {onclick}>
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>
</button>
