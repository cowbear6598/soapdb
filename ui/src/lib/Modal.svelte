<script lang="ts">
  import type { Snippet } from 'svelte'

  let { onclose, top = false, children }: { onclose: () => void; top?: boolean; children: Snippet } = $props()
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<div class="backdrop" class:top role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  {@render children()}
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.5); display: grid; place-items: center; z-index: 10; }
  .backdrop.top { place-items: start center; padding-top: 18vh; }
  .backdrop :global(.dialog) { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5); }
</style>
