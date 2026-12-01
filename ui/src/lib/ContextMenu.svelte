<script lang="ts">
  import type { Snippet } from 'svelte'
  import { dismiss } from './dismiss'

  let { x, y, onclose, children }: { x: number; y: number; onclose: () => void; children: Snippet } = $props()

  let el: HTMLDivElement
  let left = $state(0)
  let top = $state(0)

  $effect(() => {
    // Open at the pointer, flipped back inside the window near the edges.
    const box = el.getBoundingClientRect()
    left = Math.max(4, Math.min(x, innerWidth - box.width - 4))
    top = Math.max(4, Math.min(y, innerHeight - box.height - 4))
  })
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div class="menu context" role="menu" tabindex="-1" bind:this={el} {@attach dismiss(onclose)} style:left="{left}px" style:top="{top}px" onclick={onclose}>
  {@render children()}
</div>

<style>
  .context { position: fixed; min-width: 160px; z-index: 40; }
</style>
