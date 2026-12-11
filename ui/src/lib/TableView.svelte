<script lang="ts">
  import { onMount } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { confirm } from '@tauri-apps/plugin-dialog'
  import { api, quote, type Cell, type Change, type ColumnInfo, type ResultColumn } from './api'
  import ContextMenu from './ContextMenu.svelte'
  import Grid, { type GridCell, type GridColumn, type GridRow } from './Grid.svelte'
  import Icon from './Icon.svelte'
  import { hotkey, KEYS, pressed } from './keys'
  import Modal from './Modal.svelte'
  import ValueModal from './ValueModal.svelte'
  import { openConsole, type TableTab } from './tabs.svelte'
  import { attempt, notify, withPassword } from './ui.svelte'

  let { tab, active }: { tab: TableTab; active: boolean } = $props()

  let grid = $state<Grid>()
  let info = $state<ColumnInfo[]>([])
  let resultColumns = $state<ResultColumn[]>([])
  let original = $state<Cell[][]>([])
  let pageSql = $state('')
  /** row → column → new value, for loaded rows. */
  let edits = $state<Record<number, Record<number, Cell>>>({})
  const deleted = new SvelteSet<number>()
  let inserted = $state<{ cells: GridCell[] }[]>([])

  let filterInput = $state('')
  let orderInput = $state('')
  let filter = ''
  let order = $state('')
  let offset = $state(0)
  let limit = $state(Number(localStorage.getItem('pageSize')) || 500)
  let total = $state<number | null>(null)
  let loading = $state(false)
  let error = $state<string | null>(null)
  let menu = $state<{ x: number; y: number } | null>(null)
  let viewer = $state<{ r: number; c: number } | null>(null)
  let preview = $state<string[] | null>(null)
  let submitting = $state(false)
  let seq = 0

  const pending = $derived(
    Object.keys(edits).filter((r) => !deleted.has(Number(r))).length + deleted.size + inserted.length,
  )

  const columns = $derived<GridColumn[]>(
    info.map((c, i) => ({
      name: c.name,
      type: c.data_type,
      numeric: resultColumns[i]?.numeric ?? false,
      readonly: !c.writable,
      key: c.primary_key !== null,
      detail: [
        c.nullable ? 'null' : 'not null',
        c.identity && 'identity',
        c.computed && 'computed',
        c.default && `default ${c.default}`,
      ]
        .filter(Boolean)
        .join(' · '),
    })),
  )

  const rows = $derived<GridRow[]>([
    ...original.map((cells, r) => {
      const e = edits[r]
      if (!e && !deleted.has(r)) return { cells }
      const changed = new Set(Object.keys(e ?? {}).map(Number))
      return {
        cells: cells.map((v, c) => (changed.has(c) ? e![c] : v)),
        changed,
        status: deleted.has(r) ? ('deleted' as const) : undefined,
      }
    }),
    ...inserted.map((row) => ({ cells: row.cells, status: 'new' as const })),
  ])

  const sortState = $derived.by(() => {
    const m = /^\[((?:[^\]]|]])+)]\s+(ASC|DESC)$/i.exec(order.trim())
    if (!m) return null
    const col = info.findIndex((c) => c.name === m[1].replace(/]]/g, ']'))
    return col === -1 ? null : { col, desc: m[2].toUpperCase() === 'DESC' }
  })

  onMount(() => {
    load(true)
  })

  $effect(() => {
    if (active) queueMicrotask(() => grid?.focus())
  })

  function clearChanges() {
    edits = {}
    deleted.clear()
    inserted = []
  }

  async function guard() {
    return !pending || (await confirm(`Discard ${pending} unsaved change${pending === 1 ? '' : 's'}?`, { title: 'soapdb', kind: 'warning' }))
  }

  async function load(recount = false) {
    const my = ++seq
    loading = true
    error = null
    try {
      const page = await withPassword(() =>
        api.tablePage(tab.id, { table: tab.table, filter, order, offset, limit }, recount),
      )
      if (my !== seq || !page) return
      info = page.info
      pageSql = page.sql
      resultColumns = page.columns
      original = page.rows
      clearChanges()
      if (recount || total === null) count()
    } catch (e) {
      if (my === seq) error = String(e)
    } finally {
      if (my === seq) loading = false
    }
  }

  async function count() {
    total = null
    try {
      total = await api.tableCount(tab.id, tab.table, filter)
    } catch {
      total = null
    }
  }

  async function reload() {
    if (await guard()) load(true)
  }

  async function applyFilter() {
    if (!(await guard())) return
    filter = filterInput
    order = orderInput
    offset = 0
    load(true)
  }

  async function go(to: number) {
    if (to === offset || !(await guard())) return
    offset = Math.max(0, to)
    load()
  }

  async function sortBy(c: number) {
    if (!(await guard())) return
    const name = quote(info[c].name)
    const s = sortState
    order = s?.col !== c ? `${name} ASC` : s.desc ? '' : `${name} DESC`
    orderInput = order
    offset = 0
    load()
  }

  function edit(r: number, c: number, v: Cell) {
    if (r >= original.length) {
      inserted[r - original.length].cells[c] = v
      return
    }
    const row = { ...(edits[r] ?? {}) }
    if (v === original[r][c]) delete row[c]
    else row[c] = v
    if (Object.keys(row).length) edits[r] = row
    else delete edits[r]
  }

  function addRows(count = 1) {
    inserted.push(...Array.from({ length: count }, () => ({ cells: info.map(() => undefined) })))
    queueMicrotask(() => grid?.focus())
  }

  function deleteRows(list: number[]) {
    const extra = list.filter((r) => r >= original.length).map((r) => r - original.length)
    inserted = inserted.filter((_, i) => !extra.includes(i))
    for (const r of list) if (r < original.length) deleted.add(r)
  }

  function revertRows(list: number[]) {
    deleteRows(list.filter((r) => r >= original.length))
    for (const r of list) {
      delete edits[r]
      deleted.delete(r)
    }
  }

  const selectedRows = () => grid?.selectedRows() ?? []

  const byName = (cells: GridCell[], only?: (c: number) => boolean) => {
    const out: Record<string, Cell> = {}
    cells.forEach((v, c) => {
      if (v !== undefined && (!only || only(c))) out[info[c].name] = v
    })
    return out
  }

  function changes(): Change[] {
    const out: Change[] = []
    original.forEach((cells, r) => {
      if (deleted.has(r)) out.push({ kind: 'delete', original: byName(cells) })
      else if (edits[r]) {
        const e = edits[r]
        out.push({ kind: 'update', original: byName(cells), values: byName(cells.map((_, c) => (c in e ? e[c] : undefined))) })
      }
    })
    for (const row of inserted) out.push({ kind: 'insert', values: byName(row.cells) })
    return out
  }

  async function showPreview() {
    preview = (await attempt(() => api.previewChanges(tab.id, tab.table, changes()))) ?? null
  }

  async function submit() {
    if (!pending || submitting) return
    submitting = true
    try {
      const n = await api.applyChanges(tab.id, tab.table, changes())
      preview = null
      notify(`${n} row${n === 1 ? '' : 's'} affected`)
      await load(true)
    } catch (e) {
      notify(String(e), true)
    } finally {
      submitting = false
    }
  }

  function keydown(e: KeyboardEvent) {
    if (pressed(e, KEYS.submit)) {
      e.preventDefault()
      submit()
    }
  }

  const queryInConsole = () => openConsole(tab.profileId, tab.table.database, pageSql + ';\n')

  function setLimit(v: number) {
    limit = Math.max(10, Math.min(10000, Math.round(v) || 500))
    localStorage.setItem('pageSize', String(limit))
    reload()
  }

  const shownTo = $derived(offset + original.length)
  const fmt = (n: number) => n.toLocaleString()
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="table" onkeydown={keydown}>
  <div class="toolbar">
    <button class="ghost" title="Reload" onclick={reload} disabled={loading}>
      <span class:spin={loading}><Icon name="refresh" /></span>
    </button>
    <span class="sep"></span>
    <button class="ghost" title="First page" disabled={offset === 0 || loading} onclick={() => go(0)}><Icon name="first" /></button>
    <button class="ghost" title="Previous page" disabled={offset === 0 || loading} onclick={() => go(offset - limit)}><Icon name="prev" /></button>
    <span class="range muted">
      {original.length ? `${fmt(offset + 1)}–${fmt(shownTo)}` : '0'} of
      {#if total === null}<button class="ghost count" onclick={count} title="Count rows">?</button>{:else}{fmt(total)}{/if}
    </span>
    <button
      class="ghost"
      title="Next page"
      disabled={loading || original.length < limit || (total !== null && shownTo >= total)}
      onclick={() => go(offset + limit)}><Icon name="next" /></button
    >
    <button
      class="ghost"
      title="Last page"
      disabled={loading || total === null || shownTo >= total}
      onclick={() => total !== null && go(Math.max(0, Math.floor((total - 1) / limit) * limit))}><Icon name="last" /></button
    >
    <select value={String(limit)} title="Page size" onchange={(e) => setLimit(Number(e.currentTarget.value))}>
      {#each [100, 500, 1000, 5000] as n (n)}<option value={String(n)}>{n} rows</option>{/each}
    </select>
    <span class="sep"></span>
    <button class="ghost" title="Add row" onclick={() => addRows()} disabled={!info.length}><Icon name="plus" /></button>
    <button class="ghost" title={`Delete selected rows (${hotkey(KEYS.deleteRows)})`} onclick={() => deleteRows(selectedRows())} disabled={!rows.length}><Icon name="minus" /></button>
    <button class="ghost" title="Revert all changes" onclick={clearChanges} disabled={!pending}><Icon name="undo" /></button>
    <button class="ghost" title="Preview the SQL Submit will run" onclick={showPreview} disabled={!pending}><Icon name="eye" /></button>
    <button class="primary submit" title={`Submit changes (${hotkey(KEYS.submit)})`} onclick={submit} disabled={!pending || submitting}>
      Submit{#if pending}&nbsp;({pending}){/if}
    </button>
    <span class="grow"></span>
    <button class="ghost" title="Open this query in a console" onclick={queryInConsole} disabled={!pageSql}><Icon name="console" /></button>
    <span class="name muted mono">{tab.table.database}.{tab.table.schema}.{tab.table.name}</span>
  </div>
  <div class="filters">
    <span class="kw mono">WHERE</span>
    <input
      class="mono"
      bind:value={filterInput}
      placeholder="e.g. Status = 1 AND CreatedAt > '2024-01-01'"
      spellcheck="false"
      onkeydown={(e) => e.key === 'Enter' && applyFilter()}
    />
    <span class="kw mono">ORDER BY</span>
    <input
      class="mono order"
      bind:value={orderInput}
      placeholder="primary key"
      spellcheck="false"
      onkeydown={(e) => e.key === 'Enter' && applyFilter()}
    />
  </div>
  {#if error}
    <div class="error mono">{error}</div>
  {/if}
  <div class="gridwrap">
    <Grid
      bind:this={grid}
      {columns}
      {rows}
      editable
      firstRowNumber={offset + 1}
      sort={sortState}
      onsort={sortBy}
      onedit={edit}
      ondeleterows={deleteRows}
      onaddrows={addRows}
      oncontext={(e) => (menu = { x: e.clientX, y: e.clientY })}
      onopenvalue={(r, c) => (viewer = { r, c })}
    />
  </div>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} onclose={() => (menu = null)}>
    <button onclick={() => grid?.copy()}>Copy</button>
    <button onclick={() => grid?.copy(true)}>Copy with headers</button>
    <button onclick={() => attempt(async () => grid?.paste())}>Paste</button>
    <button
      onclick={() => {
        const s = grid?.selection()
        if (s) viewer = { r: s.r0, c: s.c0 }
      }}>Edit value…</button
    >
    <hr />
    <button onclick={() => grid?.fill(null)}>Set NULL</button>
    <button onclick={() => addRows()}>Add row</button>
    <button onclick={() => deleteRows(selectedRows())}>Delete rows</button>
    <button onclick={() => revertRows(selectedRows())}>Revert selected</button>
  </ContextMenu>
{/if}

{#if viewer}
  {@const col = columns[viewer.c]}
  {@const row = rows[viewer.r]}
  {#if col && row}
    <ValueModal
      title={col.name}
      detail={col.type}
      value={row.cells[viewer.c]}
      editable={!col.readonly && row.status !== 'deleted'}
      onsave={(v) => viewer && edit(viewer.r, viewer.c, v)}
      onclose={() => {
        viewer = null
        grid?.focus()
      }}
    />
  {/if}
{/if}

{#if preview}
  <Modal onclose={() => (preview = null)}>
    <div class="dialog preview">
      <div class="title">Pending changes <span class="muted">· run in one transaction</span></div>
      <pre class="mono">{preview.join(';\n\n')};</pre>
      <div class="actions">
        <button class="ghost" onclick={() => (preview = null)}>Close</button>
        <button class="primary" onclick={submit} disabled={submitting}>Submit</button>
      </div>
    </div>
  </Modal>
{/if}

<style>
  .table { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .range { font-size: 12px; padding: 0 4px; display: flex; align-items: center; gap: 4px; white-space: nowrap; }
  .count { padding: 0 6px !important; color: var(--blue) !important; }
  .submit { padding: 3px 10px; margin-left: 4px; }
  .name { font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .filters { display: flex; align-items: center; gap: 6px; padding: 4px 8px; border-bottom: 1px solid var(--border); }
  .filters .kw { color: var(--purple); font-size: 11.5px; font-weight: 600; }
  .filters input { flex: 3; font-size: 12px; padding: 3px 8px; }
  .filters input.order { flex: 1; }
  .error { padding: 8px 12px; color: var(--red); font-size: 12px; white-space: pre-wrap; border-bottom: 1px solid var(--border); user-select: text; -webkit-user-select: text; }
  .gridwrap { flex: 1; min-height: 0; }
  .preview { width: min(820px, 90vw); max-height: 80vh; padding: 14px; display: flex; flex-direction: column; gap: 10px; }
  .preview .title { font-weight: 600; }
  .preview pre { flex: 1; overflow: auto; margin: 0; padding: 10px; background: var(--bg); border: 1px solid var(--border); border-radius: 5px; font-size: 12px; white-space: pre-wrap; user-select: text; -webkit-user-select: text; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
