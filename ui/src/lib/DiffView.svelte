<script lang="ts" module>
  import { EditorState } from '@codemirror/state'
  import { EditorView } from '@codemirror/view'
  import { MSSQL, sql } from '@codemirror/lang-sql'
  import { sqlLook } from './cm'

  const theme = EditorView.theme(
    { '&': { fontSize: '12.5px' }, '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'transparent' } },
    { dark: true },
  )
  const extensions = [sqlLook, theme, sql({ dialect: MSSQL }), EditorState.readOnly.of(true), EditorView.lineWrapping]
</script>

<script lang="ts">
  import { MergeView } from '@codemirror/merge'

  // Source on the left, target on the right. Applying turns the target into the
  // source, so the target is the "before": what goes is red there, what comes is green here.
  let { source, target }: { source: string; target: string } = $props()

  let el: HTMLDivElement

  $effect(() => {
    const view = new MergeView({
      a: { doc: target, extensions },
      b: { doc: source, extensions },
      orientation: 'b-a',
      parent: el,
      collapseUnchanged: { margin: 3, minSize: 8 },
    })
    return () => view.destroy()
  })
</script>

<div class="diff" bind:this={el}></div>

<style>
  .diff { height: 100%; overflow: auto; user-select: text; -webkit-user-select: text; }
  .diff :global(.cm-mergeView) { min-height: 100%; background: var(--bg); }
  .diff :global(.cm-mergeViewEditor) { min-width: 0; }
</style>
