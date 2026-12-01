<script lang="ts">
  import { onMount } from 'svelte'
  import { EditorView, basicSetup } from 'codemirror'
  import { Compartment, EditorState, Prec, StateEffect, StateField, type Range } from '@codemirror/state'
  import { Decoration, keymap, type DecorationSet } from '@codemirror/view'
  import { MSSQL, sql } from '@codemirror/lang-sql'
  import { oneDark } from '@codemirror/theme-one-dark'
  import type { CompletionSchema } from './api'

  interface Props {
    value?: string
    schema?: CompletionSchema
    /** `all`: run the whole script (or the selection) instead of the statement at the caret. */
    onrun?: (all: boolean) => void
    onchange?: (value: string) => void
  }
  let { value = '', schema = {}, onrun, onchange }: Props = $props()

  let el: HTMLDivElement
  let view: EditorView | undefined
  const language = new Compartment()

  const langExt = (s: CompletionSchema) => sql({ dialect: MSSQL, schema: s, defaultSchema: 'dbo', upperCaseKeywords: true })

  // What just ran flashes briefly; an error line stays marked until the text changes.
  const setFlash = StateEffect.define<[number, number] | null>()
  const setErrorLine = StateEffect.define<number | null>()
  const flashMark = Decoration.mark({ class: 'cm-ran' })
  const errorMark = Decoration.line({ class: 'cm-error-line' })

  const marks = StateField.define<{ flash: DecorationSet; error: DecorationSet }>({
    create: () => ({ flash: Decoration.none, error: Decoration.none }),
    update(v, tr) {
      let { flash, error } = v
      flash = flash.map(tr.changes)
      if (tr.docChanged) error = Decoration.none
      for (const e of tr.effects) {
        if (e.is(setFlash)) {
          const r = e.value
          flash = r && r[1] > r[0] ? Decoration.set([flashMark.range(r[0], Math.min(r[1], tr.state.doc.length))]) : Decoration.none
        }
        if (e.is(setErrorLine)) {
          const n = e.value
          const ranges: Range<Decoration>[] = []
          if (n !== null && n < tr.state.doc.lines) ranges.push(errorMark.range(tr.state.doc.line(n + 1).from))
          error = Decoration.set(ranges)
        }
      }
      return { flash, error }
    },
    provide: (f) => [EditorView.decorations.from(f, (v) => v.flash), EditorView.decorations.from(f, (v) => v.error)],
  })

  const theme = EditorView.theme(
    {
      '&': { height: '100%', backgroundColor: 'var(--bg)', fontSize: '13px' },
      '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '1.6' },
      '.cm-gutters': { backgroundColor: 'var(--bg)', border: 'none', color: 'var(--faint)' },
      '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'rgba(255,255,255,0.03)' },
      '&.cm-focused': { outline: 'none' },
      '.cm-ran': { backgroundColor: 'color-mix(in srgb, var(--accent) 22%, transparent)', transition: 'background-color 0.6s' },
      '.cm-error-line': { backgroundColor: 'color-mix(in srgb, var(--red) 16%, transparent)' },
    },
    { dark: true },
  )

  onMount(() => {
    view = new EditorView({
      parent: el,
      state: EditorState.create({
        doc: value,
        extensions: [
          Prec.highest(
            keymap.of([
              { key: 'Mod-Enter', run: () => (onrun?.(false), true) },
              { key: 'Shift-Mod-Enter', run: () => (onrun?.(true), true) },
            ]),
          ),
          basicSetup,
          oneDark,
          theme,
          marks,
          language.of(langExt(schema)),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) onchange?.(u.state.doc.toString())
          }),
        ],
      }),
    })
    view.focus()
    return () => view?.destroy()
  })

  $effect(() => {
    const s = schema
    view?.dispatch({ effects: language.reconfigure(langExt(s)) })
  })

  /** The selection, as UTF-16 positions (what the backend expects). */
  export function selection(): [number, number] {
    const r = view!.state.selection.main
    return [r.from, r.to]
  }

  export function text() {
    return view?.state.doc.toString() ?? ''
  }

  export function flash(range: [number, number] | null) {
    view?.dispatch({ effects: setFlash.of(range) })
    setTimeout(() => view?.dispatch({ effects: setFlash.of(null) }), 700)
  }

  export function markError(line: number | null) {
    view?.dispatch({ effects: setErrorLine.of(line) })
  }

  export function gotoLine(line: number) {
    if (!view || line >= view.state.doc.lines) return
    const pos = view.state.doc.line(line + 1).from
    view.dispatch({ selection: { anchor: pos }, scrollIntoView: true })
    view.focus()
  }

  export function focus() {
    view?.focus()
  }

</script>

<div class="editor" bind:this={el}></div>

<style>
  .editor { height: 100%; overflow: hidden; user-select: text; -webkit-user-select: text; }
</style>
