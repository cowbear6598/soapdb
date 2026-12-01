<script lang="ts">
  // A drag handle on the right (x) or bottom (y) edge of its positioned parent.
  let { axis, ondrag, onend }: { axis: 'x' | 'y'; ondrag: (pos: number) => void; onend?: () => void } = $props()

  let dragging = $state(false)

  function down(e: PointerEvent) {
    e.preventDefault()
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    dragging = true
    document.documentElement.dataset.resizing = axis
  }

  function move(e: PointerEvent) {
    if (dragging) ondrag(axis === 'x' ? e.clientX : e.clientY)
  }

  function up() {
    if (!dragging) return
    dragging = false
    delete document.documentElement.dataset.resizing
    onend?.()
  }
</script>

<div
  class="resizer {axis}"
  class:dragging
  role="separator"
  aria-orientation={axis === 'x' ? 'vertical' : 'horizontal'}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
></div>

<style>
  .resizer { position: absolute; z-index: 15; touch-action: none; }
  .x { top: 0; bottom: 0; right: -3px; width: 6px; cursor: col-resize; }
  .y { left: 0; right: 0; bottom: -3px; height: 6px; cursor: row-resize; }
  .resizer::after { content: ''; position: absolute; background: var(--accent); opacity: 0; transition: opacity 0.12s; }
  .x::after { top: 0; bottom: 0; left: 2px; width: 2px; }
  .y::after { left: 0; right: 0; top: 2px; height: 2px; }
  .resizer:hover::after, .dragging::after { opacity: 0.8; transition-delay: 0.15s; }
  .dragging::after { transition-delay: 0s; }
  :global(html[data-resizing='x'] *) { cursor: col-resize !important; user-select: none !important; }
  :global(html[data-resizing='y'] *) { cursor: row-resize !important; user-select: none !important; }
</style>
