<script lang="ts" module>
  import type { Cell } from './api'
  import { KEYS, pressed } from './keys'

  export interface GridColumn {
    name: string
    type: string
    numeric: boolean
    readonly?: boolean
    key?: boolean
    /** Extra text for the header tooltip. */
    detail?: string
  }

  /** `undefined` in a new row: not set, so the column default applies. */
  export type GridCell = Cell | undefined

  export interface GridRow {
    cells: GridCell[]
    status?: 'new' | 'deleted'
    changed?: Set<number>
  }

  export interface Range {
    r0: number
    r1: number
    c0: number
    c1: number
  }

  const ROW = 24
  const NUM_WIDTH = 52
</script>

<script lang="ts">
  interface Props {
    columns: GridColumn[]
    rows: GridRow[]
    editable?: boolean
    /** Number shown for the first row (the page offset + 1). */
    firstRowNumber?: number
    sort?: { col: number; desc: boolean } | null
    onsort?: (col: number) => void
    onedit?: (row: number, col: number, value: Cell) => void
    oncontext?: (e: MouseEvent, row: number, col: number) => void
    ondeleterows?: (rows: number[]) => void
    onaddrows?: (count: number) => void
    onopenvalue?: (row: number, col: number) => void
  }
  let {
    columns,
    rows,
    editable = false,
    firstRowNumber = 1,
    sort = null,
    onsort,
    onedit,
    oncontext,
    ondeleterows,
    onaddrows,
    onopenvalue,
  }: Props = $props()

  let scroller: HTMLDivElement
  let scrollTop = $state(0)
  let viewHeight = $state(400)
  let widths = $state<number[]>([])

  let anchor = $state({ r: 0, c: 0 })
  let head = $state({ r: 0, c: 0 })
  let selecting = false
  let editing = $state<{ r: number; c: number; value: string } | null>(null)
  let editInput = $state<HTMLInputElement>()

  let lastColumns: GridColumn[] | null = null
  $effect.pre(() => {
    if (columns === lastColumns) return
    lastColumns = columns
    widths = columns.map((col, c) => initialWidth(col, c))
    anchor = { r: 0, c: 0 }
    head = { r: 0, c: 0 }
    editing = null
    if (scroller) scroller.scrollTop = 0
  })

  function initialWidth(col: GridColumn, c: number) {
    let chars = col.name.length + (col.key ? 3 : 0)
    for (const row of rows.slice(0, 60)) {
      const v = row.cells[c]
      const text = v === null || v === undefined ? '<null>' : v.split('\n', 1)[0]
      chars = Math.max(chars, Math.min(text.length, 60))
    }
    return Math.max(64, Math.min(380, Math.round(chars * 7.4 + 22)))
  }

  const offsets = $derived.by(() => {
    const out = [NUM_WIDTH]
    for (const w of widths) out.push(out[out.length - 1] + w)
    return out
  })
  const totalWidth = $derived(offsets[offsets.length - 1] ?? NUM_WIDTH)

  const start = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 10))
  const end = $derived(Math.min(rows.length, start + Math.ceil(viewHeight / ROW) + 20))
  const visible = $derived(rows.slice(start, end).map((row, i) => ({ row, r: start + i })))

  const range = $derived<Range>({
    r0: Math.min(anchor.r, head.r),
    r1: Math.max(anchor.r, head.r),
    c0: Math.min(anchor.c, head.c),
    c1: Math.max(anchor.c, head.c),
  })

  export function selection(): Range {
    return range
  }

  export function focus() {
    scroller?.focus()
  }

  const inRange = (r: number, c: number) => r >= range.r0 && r <= range.r1 && c >= range.c0 && c <= range.c1

  function clampPos(r: number, c: number) {
    return { r: Math.max(0, Math.min(rows.length - 1, r)), c: Math.max(0, Math.min(columns.length - 1, c)) }
  }

  function select(r: number, c: number, extend: boolean) {
    const p = clampPos(r, c)
    head = p
    if (!extend) anchor = p
    reveal(p.r, p.c)
  }

  function reveal(r: number, c: number) {
    if (!scroller) return
    const top = (r + 1) * ROW
    const viewTop = scroller.scrollTop + ROW
    if (top < viewTop) scroller.scrollTop = top - ROW
    else if (top + ROW > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + ROW - scroller.clientHeight
    const left = offsets[c]
    const right = offsets[c + 1]
    if (left < scroller.scrollLeft + NUM_WIDTH) scroller.scrollLeft = left - NUM_WIDTH
    else if (right > scroller.scrollLeft + scroller.clientWidth) scroller.scrollLeft = right - scroller.clientWidth
  }

  function canEdit(r: number, c: number, from = rows) {
    return editable && !columns[c]?.readonly && from[r] && from[r].status !== 'deleted'
  }

  function startEdit(r: number, c: number, initial?: string) {
    if (!canEdit(r, c)) return
    const v = rows[r].cells[c]
    editing = { r, c, value: initial ?? (v ?? '') }
    reveal(r, c)
    queueMicrotask(() => {
      editInput?.focus()
      if (initial === undefined) editInput?.select()
    })
  }

  function commitEdit(move?: [number, number]) {
    if (!editing) return
    const { r, c, value } = editing
    editing = null
    const before = rows[r]?.cells[c]
    if (value !== (before ?? '') || before === null || before === undefined) {
      // Leaving an untouched NULL or default cell with an empty value keeps it as it was.
      if (!(value === '' && (before === null || before === undefined))) onedit?.(r, c, value)
    }
    if (move) select(r + move[0], c + move[1], false)
    scroller?.focus()
  }

  function cancelEdit() {
    editing = null
    scroller?.focus()
  }

  function editKey(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Enter') {
      e.preventDefault()
      commitEdit([0, 0])
    } else if (e.key === 'Escape') {
      e.preventDefault()
      cancelEdit()
    } else if (e.key === 'Tab') {
      e.preventDefault()
      commitEdit([0, e.shiftKey ? -1 : 1])
    }
  }

  /** The last copy, so pasting it back keeps NULLs and values holding tabs or line breaks. */
  let copied: { text: string; cells: GridCell[][] } | null = null

  export async function copy(withHeaders = false) {
    const cells = rows.slice(range.r0, range.r1 + 1).map((row) => row.cells.slice(range.c0, range.c1 + 1))
    let text = cells.map((row) => row.map((v) => v ?? '').join('\t')).join('\n')
    if (withHeaders) text = columns.slice(range.c0, range.c1 + 1).map((c) => c.name).join('\t') + '\n' + text
    copied = withHeaders ? null : { text, cells }
    await navigator.clipboard.writeText(text)
  }

  export function fill(v: Cell) {
    for (let r = range.r0; r <= range.r1; r++)
      for (let c = range.c0; c <= range.c1; c++) if (canEdit(r, c) && v !== rows[r].cells[c]) onedit?.(r, c, v)
  }

  /**
   * Writes clipboard text into the cells, from the top-left of the selection.
   * A single copied value fills the whole selection. Rows pasted onto a new row
   * that don't fit get new rows of their own.
   */
  export function pasteText(text: string) {
    if (!editable || editing || !rows.length) return
    let block: GridCell[][]
    if (copied && copied.text === text) block = copied.cells
    else {
      const lines = text.replace(/\r\n?/g, '\n').split('\n')
      if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop()
      block = lines.map((line) => line.split('\t'))
    }
    if (!block.length) return
    const [first] = block[0]
    if (block.length === 1 && block[0].length === 1 && first !== undefined) return fill(first)
    const width = block.reduce((w, line) => Math.max(w, line.length), 0)
    const missing = range.r0 + block.length - rows.length
    if (missing > 0 && rows[range.r0].status === 'new') onaddrows?.(missing)
    const r1 = Math.min(rows.length - 1, range.r0 + block.length - 1)
    const c1 = Math.min(columns.length - 1, range.c0 + width - 1)
    const { r0, c0 } = range
    // Read once: each edit of a loaded row makes the owner rebuild `rows`.
    const before = rows
    for (let r = r0; r <= r1; r++)
      for (let c = c0; c <= c1; c++) {
        const v = block[r - r0][c - c0]
        if (v !== undefined && canEdit(r, c, before) && v !== before[r].cells[c]) onedit?.(r, c, v)
      }
    anchor = { r: r0, c: c0 }
    head = { r: r1, c: c1 }
  }

  /** For the context menu. ⌘V / Ctrl+V arrives as a paste event instead, which needs no clipboard permission. */
  export async function paste() {
    pasteText(await navigator.clipboard.readText())
  }

  function onpaste(e: ClipboardEvent) {
    if (editing || !editable) return
    const text = e.clipboardData?.getData('text/plain')
    if (text === undefined) return
    e.preventDefault()
    pasteText(text)
  }

  export function selectedRows() {
    const out = []
    for (let r = range.r0; r <= range.r1; r++) out.push(r)
    return out
  }

  function keydown(e: KeyboardEvent) {
    if (editing || !rows.length) return
    const mod = e.metaKey || e.ctrlKey
    const page = Math.max(1, Math.floor(scroller.clientHeight / ROW) - 1)
    const moves: Record<string, [number, number]> = {
      ArrowUp: [-1, 0],
      ArrowDown: [1, 0],
      ArrowLeft: [0, -1],
      ArrowRight: [0, 1],
      PageUp: [-page, 0],
      PageDown: [page, 0],
    }
    if (moves[e.key]) {
      e.preventDefault()
      let [dr, dc] = moves[e.key]
      if (mod) [dr, dc] = [dr * rows.length, dc * columns.length]
      select(head.r + dr, head.c + dc, e.shiftKey)
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault()
      const atEnd = e.key === 'End'
      select(mod ? (atEnd ? rows.length - 1 : 0) : head.r, atEnd ? columns.length - 1 : 0, e.shiftKey)
    } else if (e.key === 'Tab') {
      e.preventDefault()
      select(head.r, head.c + (e.shiftKey ? -1 : 1), false)
    } else if (mod && e.key === 'a') {
      e.preventDefault()
      anchor = { r: 0, c: 0 }
      head = { r: rows.length - 1, c: columns.length - 1 }
    } else if (mod && e.key === 'c') {
      e.preventDefault()
      copy()
    } else if (pressed(e, KEYS.deleteRows) && editable) {
      e.preventDefault()
      ondeleterows?.(selectedRows())
    } else if (e.key === 'Enter' && e.shiftKey) {
      e.preventDefault()
      onopenvalue?.(head.r, head.c)
    } else if (e.key === 'Enter' || e.key === 'F2') {
      e.preventDefault()
      startEdit(head.r, head.c)
    } else if (e.key.length === 1 && !mod && !e.altKey && canEdit(head.r, head.c)) {
      e.preventDefault()
      anchor = head
      startEdit(head.r, head.c, e.key)
    }
  }

  function cellDown(e: MouseEvent, r: number, c: number) {
    if (e.button !== 0) return
    if (editing) commitEdit()
    selecting = true
    select(r, c, e.shiftKey)
    scroller.focus()
  }

  function rowDown(e: MouseEvent, r: number) {
    if (e.button !== 0) return
    if (editing) commitEdit()
    const extend = e.shiftKey
    if (!extend) anchor = { r, c: 0 }
    else anchor = { r: anchor.r, c: 0 }
    head = { r, c: columns.length - 1 }
    selecting = true
    scroller.focus()
  }

  function cellEnter(r: number, c: number) {
    if (selecting) head = clampPos(r, c)
  }

  function context(e: MouseEvent, r: number, c: number) {
    e.preventDefault()
    if (!inRange(r, c)) select(r, c, false)
    oncontext?.(e, r, c)
  }

  let resizing: { c: number; x: number; w: number } | null = null
  function resizeDown(e: PointerEvent, c: number) {
    e.stopPropagation()
    e.preventDefault()
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    resizing = { c, x: e.clientX, w: widths[c] }
  }
  function resizeMove(e: PointerEvent) {
    if (resizing) widths[resizing.c] = Math.max(40, resizing.w + e.clientX - resizing.x)
  }
  function resizeUp() {
    resizing = null
  }

  function display(v: GridCell) {
    if (v === null) return '<null>'
    if (v === undefined) return '<default>'
    const nl = v.indexOf('\n')
    return nl === -1 ? v : v.slice(0, nl) + ' …'
  }
</script>

<svelte:window onmouseup={() => (selecting = false)} />

<div
  class="grid"
  tabindex="0"
  role="grid"
  bind:this={scroller}
  bind:clientHeight={viewHeight}
  onscroll={() => (scrollTop = scroller.scrollTop)}
  onkeydown={keydown}
  {onpaste}
>
  <div class="inner" style:width="{totalWidth}px" style:height="{(rows.length + 1) * ROW}px">
    <div class="header" style:width="{totalWidth}px">
      <div class="num corner"></div>
      {#each columns as col, c (c)}
        <div
          class="th"
          class:numeric={col.numeric}
          style:left="{offsets[c]}px"
          style:width="{widths[c]}px"
          title="{col.name}  {col.type}{col.detail ? `\n${col.detail}` : ''}"
          role="columnheader"
          tabindex="-1"
          onclick={() => onsort?.(c)}
          onkeydown={() => {}}
        >
          {#if col.key}<span class="key">PK</span>{/if}
          <span class="name">{col.name}</span>
          {#if sort?.col === c}<span class="sort">{sort.desc ? '↓' : '↑'}</span>{/if}
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <span
            class="resize"
            role="separator"
            onpointerdown={(e) => resizeDown(e, c)}
            onpointermove={resizeMove}
            onpointerup={resizeUp}
            onclick={(e) => e.stopPropagation()}
            onkeydown={() => {}}
            tabindex="-1"
          ></span>
        </div>
      {/each}
    </div>

    {#each visible as { row, r } (r)}
      <div
        class="row"
        class:new={row.status === 'new'}
        class:deleted={row.status === 'deleted'}
        class:odd={r % 2 === 1}
        style:top="{(r + 1) * ROW}px"
        style:width="{totalWidth}px"
      >
        <div class="num" role="rowheader" tabindex="-1" onmousedown={(e) => rowDown(e, r)} oncontextmenu={(e) => context(e, r, 0)}>
          {row.status === 'new' ? '+' : r + firstRowNumber}
        </div>
        {#each columns as col, c (c)}
          {@const v = row.cells[c]}
          <div
            class="td"
            class:numeric={col.numeric}
            class:null={v === null || v === undefined}
            class:selected={inRange(r, c)}
            class:head={head.r === r && head.c === c}
            class:changed={row.changed?.has(c)}
            style:left="{offsets[c]}px"
            style:width="{widths[c]}px"
            role="gridcell"
            tabindex="-1"
            onmousedown={(e) => cellDown(e, r, c)}
            onmouseenter={() => cellEnter(r, c)}
            ondblclick={() => (canEdit(r, c) ? startEdit(r, c) : onopenvalue?.(r, c))}
            oncontextmenu={(e) => context(e, r, c)}
          >
            {display(v)}
          </div>
        {/each}
      </div>
    {/each}

    {#if editing}
      <input
        class="editor"
        class:numeric={columns[editing.c]?.numeric}
        bind:this={editInput}
        bind:value={editing.value}
        style:top="{(editing.r + 1) * ROW}px"
        style:left="{offsets[editing.c]}px"
        style:width="{Math.max(widths[editing.c], 120)}px"
        spellcheck="false"
        onkeydown={editKey}
        onblur={() => commitEdit()}
      />
    {/if}
  </div>
  {#if !rows.length}
    <div class="empty muted">No rows</div>
  {/if}
</div>

<style>
  .grid { position: relative; overflow: auto; height: 100%; outline: none; font-family: var(--mono); font-size: 12px; background: var(--bg); }
  .inner { position: relative; }
  .header { position: sticky; top: 0; height: 24px; z-index: 3; background: var(--panel); border-bottom: 1px solid var(--border); }
  .th, .td, .num { position: absolute; top: 0; height: 24px; line-height: 23px; padding: 0 8px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .th { display: flex; align-items: center; gap: 5px; font-family: var(--sans); font-weight: 600; color: var(--text); cursor: pointer; border-right: 1px solid var(--border); }
  .th:hover { background: var(--panel-2); }
  .th .name { overflow: hidden; text-overflow: ellipsis; }
  .th .key { font-size: 9px; color: var(--yellow); border: 1px solid currentColor; border-radius: 3px; padding: 0 2px; line-height: 12px; }
  .th .sort { color: var(--accent); }
  .resize { position: absolute; right: -3px; top: 0; bottom: 0; width: 7px; cursor: col-resize; z-index: 2; }
  .num { position: sticky; left: 0; width: 52px; text-align: right; color: var(--faint); background: var(--panel); border-right: 1px solid var(--border); z-index: 2; cursor: default; font-size: 11px; }
  .header .num { z-index: 4; }
  .row { position: absolute; left: 0; height: 24px; }
  .row.odd .td { background: rgba(255, 255, 255, 0.018); }
  .td { border-right: 1px solid rgba(255, 255, 255, 0.04); border-bottom: 1px solid rgba(255, 255, 255, 0.03); cursor: cell; }
  .numeric { text-align: right; }
  .th.numeric { justify-content: flex-end; }
  .td.null { color: var(--faint); font-style: italic; }
  .td.changed { background: color-mix(in srgb, var(--blue) 18%, transparent) !important; }
  .row.new .td { background: color-mix(in srgb, var(--green) 10%, transparent); }
  .row.new .num { color: var(--green); }
  .row.deleted .td { background: color-mix(in srgb, var(--red) 12%, transparent); text-decoration: line-through; color: var(--muted); }
  .row.deleted .num { color: var(--red); }
  .td.selected { background: color-mix(in srgb, var(--accent) 16%, transparent) !important; }
  .td.head { box-shadow: inset 0 0 0 1px var(--accent); }
  .editor {
    position: absolute; height: 24px; z-index: 5; border-radius: 0; padding: 0 7px;
    font-family: var(--mono); font-size: 12px; border: 1px solid var(--blue); background: var(--panel-2);
  }
  .empty { position: absolute; top: 40px; left: 0; right: 0; text-align: center; font-family: var(--sans); }
</style>
