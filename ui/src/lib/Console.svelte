<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type CompletionSchema, type Database, type Executed, type SessionInfo } from './api'
  import ContextMenu from './ContextMenu.svelte'
  import Grid, { type GridColumn, type GridRow } from './Grid.svelte'
  import Icon from './Icon.svelte'
  import Resizer from './Resizer.svelte'
  import SqlEditor from './SqlEditor.svelte'
  import ValueModal from './ValueModal.svelte'
  import { completionFor, consoleText, persist, saveConsoleText, tabs, takePending, type ConsoleTab } from './tabs.svelte'
  import { attempt, profileById, withPassword } from './ui.svelte'

  let { tab, active }: { tab: ConsoleTab; active: boolean } = $props()

  interface LogLine {
    time: string
    kind: 'info' | 'error' | 'sql'
    text: string
    line: number | null
  }

  let editor: SqlEditor
  let grid = $state<Grid>()
  let body: HTMLDivElement
  // svelte-ignore state_referenced_locally
  const initialText = takePending(tab.id) ?? consoleText(tab.id)
  let schema = $state<CompletionSchema>({})
  let databases = $state<Database[]>([])
  let info = $state<SessionInfo | null>(null)
  let running = $state(false)
  let elapsed = $state(0)
  let log = $state<LogLine[]>([])
  let results = $state<Executed[]>([])
  /** -1 is the Output tab. */
  let shown = $state(-1)
  let sort = $state<{ col: number; desc: boolean } | null>(null)
  let maxRows = $state(Number(localStorage.getItem('maxRows')) || 500)
  let editorHeight = $state<number | null>(Number(localStorage.getItem('consoleEditorHeight')) || null)
  let menu = $state<{ x: number; y: number } | null>(null)
  let viewer = $state<{ r: number; c: number } | null>(null)

  const profile = $derived(profileById(tab.profileId))
  const database = $derived(info?.database ?? tab.database)

  $effect(() => {
    const db = database
    if (!db) return
    completionFor(tab.profileId, db).then((s) => {
      if (database === db) schema = s
    })
  })

  // Saving the whole script on every keystroke lags on big scripts.
  let saveTimer: ReturnType<typeof setTimeout> | undefined
  let unsaved: string | null = null
  const flushText = () => {
    clearTimeout(saveTimer)
    // A closed tab's text was just deleted; don't write it back.
    if (unsaved !== null && tabs.list.some((t) => t.id === tab.id)) saveConsoleText(tab.id, unsaved)
    unsaved = null
  }
  function textChanged(t: string) {
    unsaved = t
    clearTimeout(saveTimer)
    saveTimer = setTimeout(flushText, 400)
  }

  onMount(() => {
    if (active) editor.focus()
    return flushText
  })

  $effect(() => {
    if (active) queueMicrotask(() => editor?.focus())
  })

  const current = $derived(shown >= 0 ? results[shown] : null)
  const columns = $derived<GridColumn[]>(
    current?.columns.map((c) => ({ name: c.name, type: c.type_name, numeric: c.numeric, readonly: true })) ?? [],
  )
  const rows = $derived.by<GridRow[]>(() => {
    if (!current) return []
    const list = current.rows.map((cells) => ({ cells }))
    if (!sort) return list
    const { col, desc } = sort
    const numeric = current.columns[col]?.numeric
    return [...list].sort((a, b) => {
      const x = a.cells[col]
      const y = b.cells[col]
      if (x === y) return 0
      if (x === null) return desc ? 1 : -1
      if (y === null) return desc ? -1 : 1
      const d = numeric ? Number(x) - Number(y) : x.localeCompare(y, undefined, { numeric: true })
      return desc ? -d : d
    })
  })

  function stamp() {
    return new Date().toLocaleTimeString([], { hour12: false })
  }

  function addLog(kind: LogLine['kind'], text: string, line: number | null = null) {
    log.push({ time: stamp(), kind, text, line })
    if (log.length > 500) log.splice(0, log.length - 500)
  }

  async function run(all: boolean) {
    if (running) return
    const [from, to] = editor.selection()
    const text = editor.text()
    running = true
    elapsed = 0
    const started = Date.now()
    const timer = setInterval(() => (elapsed = Date.now() - started), 100)
    editor.markError(null)
    try {
      const out = await withPassword(tab.profileId, () => api.run(tab.id, text, from, to, all, maxRows))
      if (!out) return
      editor.flash(out.range)
      if (out.range) addLog('sql', text.slice(out.range[0], out.range[1]))
      for (const m of out.messages) addLog(m.kind, m.text, m.line)
      results = out.results
      sort = null
      shown = out.failed || !out.results.length ? -1 : 0
      const err = out.messages.find((m) => m.kind === 'error' && m.line !== null)
      if (err) editor.markError(err.line)
      if (out.info) setInfo(out.info)
    } catch (e) {
      addLog('error', String(e))
      shown = -1
    } finally {
      clearInterval(timer)
      running = false
    }
  }

  function setInfo(i: SessionInfo) {
    info = i
    if (tab.database !== i.database) {
      tab.database = i.database
      persist()
    }
  }

  async function loadDatabases() {
    if (databases.length) return
    const list = await attempt(() => withPassword(tab.profileId, () => api.databases(tab.profileId)))
    if (list) databases = list
  }

  async function switchDatabase(name: string) {
    const i = await attempt(() => withPassword(tab.profileId, () => api.setDatabase(tab.id, name)))
    if (i) setInfo(i)
  }

  async function endTransaction(sql: 'COMMIT' | 'ROLLBACK') {
    const out = await attempt(() => api.run(tab.id, sql, 0, 0, true, 1))
    if (!out) return
    for (const m of out.messages) addLog(m.kind, m.kind === 'info' ? `${sql}: ${m.text}` : m.text)
    if (out.info) setInfo(out.info)
  }

  function setMaxRows(v: number) {
    maxRows = Math.max(1, Math.min(100000, Math.round(v) || 500))
    localStorage.setItem('maxRows', String(maxRows))
  }

  const resizeEditor = (y: number) => {
    const box = body.getBoundingClientRect()
    editorHeight = Math.max(80, Math.min(box.height - 120, Math.round(y - box.top)))
  }

  const fmt = (ms: number) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`)
</script>

<div class="console">
  <div class="toolbar">
    {#if running}
      <button class="ghost stop" title="Cancel" onclick={() => api.cancel(tab.id)}><Icon name="stop" /></button>
    {:else}
      <button class="ghost run" title="Run statement at caret or selection (⌘⏎)" onclick={() => run(false)}><Icon name="play" /></button>
      <button class="ghost run" title="Run whole script (⇧⌘⏎)" onclick={() => run(true)}><Icon name="play-all" /></button>
    {/if}
    <span class="sep"></span>
    <span class="conn" style:--c={profile?.color ?? 'var(--muted)'}>{profile?.name ?? 'missing connection'}</span>
    <select
      value={database ?? ''}
      title="Database"
      onpointerdown={loadDatabases}
      onfocus={loadDatabases}
      onchange={(e) => switchDatabase(e.currentTarget.value)}
    >
      {#if database && !databases.some((d) => d.name === database)}<option value={database}>{database}</option>{/if}
      {#if !database}<option value="">(default database)</option>{/if}
      {#each databases as d (d.name)}
        <option value={d.name} disabled={!d.available}>{d.name}</option>
      {/each}
    </select>
    {#if info && info.transactions > 0}
      <span class="tx" title="Open transactions in this console's session">TX {info.transactions}</span>
      <button class="ghost" onclick={() => endTransaction('COMMIT')}><Icon name="check" size={14} />Commit</button>
      <button class="ghost" onclick={() => endTransaction('ROLLBACK')}><Icon name="undo" size={14} />Rollback</button>
    {/if}
    <span class="grow"></span>
    {#if running}
      <span class="muted"><span class="dot"></span> running {fmt(elapsed)}</span>
    {/if}
    <label class="limit" title="Rows kept per result">
      max rows
      <input type="number" min="1" value={maxRows} onchange={(e) => setMaxRows(Number(e.currentTarget.value))} />
    </label>
  </div>

  <div class="body" bind:this={body}>
    <div class="editor" style:height={editorHeight ? `${editorHeight}px` : '45%'}>
      <SqlEditor bind:this={editor} value={initialText} {schema} onrun={run} onchange={textChanged} />
      <Resizer axis="y" ondrag={resizeEditor} onend={() => editorHeight && localStorage.setItem('consoleEditorHeight', String(editorHeight))} />
    </div>

    <div class="results">
      <div class="tabs">
        <button class:active={shown === -1} onclick={() => (shown = -1)}>
          Output{#if log.some((l) => l.kind === 'error')}<span class="count err">●</span>{/if}
        </button>
        {#each results as r, i (i)}
          <button class:active={shown === i} title={r.sql} onclick={() => ((shown = i), (sort = null))}>
            Result {i + 1}<span class="count">{r.total}</span>
          </button>
        {/each}
      </div>
      {#if shown === -1}
        <div class="log mono">
          {#each log as l, i (i)}
            <div class="line {l.kind}">
              <span class="time">{l.time}</span>
              {#if l.line !== null}
                <button class="link" onclick={() => editor.gotoLine(l.line!)}>{l.text}</button>
              {:else}
                <span class="text">{l.text}</span>
              {/if}
            </div>
          {:else}
            <div class="hint muted">
              <div><kbd>⌘⏎</kbd> runs the statement at the caret (or the selection)</div>
              <div><kbd>⇧⌘⏎</kbd> runs the whole script, batch by batch at each <code>GO</code></div>
            </div>
          {/each}
        </div>
      {:else if current}
        {#if current.total > current.rows.length}
          <div class="banner">Showing the first {current.rows.length} of {current.total} rows. Raise “max rows” to keep more.</div>
        {/if}
        <div class="gridwrap">
          <Grid
            bind:this={grid}
            {columns}
            {rows}
            {sort}
            onsort={(c) => (sort = sort?.col !== c ? { col: c, desc: false } : sort.desc ? null : { col: c, desc: true })}
            oncontext={(e) => (menu = { x: e.clientX, y: e.clientY })}
            onopenvalue={(r, c) => (viewer = { r, c })}
          />
        </div>
      {/if}
    </div>
  </div>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} onclose={() => (menu = null)}>
    <button onclick={() => grid?.copy()}>Copy</button>
    <button onclick={() => grid?.copy(true)}>Copy with headers</button>
    <button
      onclick={() => {
        const s = grid?.selection()
        if (s) viewer = { r: s.r0, c: s.c0 }
      }}>View value…</button
    >
  </ContextMenu>
{/if}

{#if viewer && current}
  {@const col = columns[viewer.c]}
  <ValueModal
    title={col?.name ?? ''}
    detail={col?.type ?? ''}
    value={rows[viewer.r]?.cells[viewer.c]}
    editable={false}
    onclose={() => {
      viewer = null
      grid?.focus()
    }}
  />
{/if}

<style>
  .console { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .conn { display: flex; align-items: center; gap: 6px; padding: 0 4px; color: var(--text); }
  .conn::before { content: ''; width: 8px; height: 8px; border-radius: 50%; background: var(--c); }
  .tx { color: var(--yellow); font-weight: 600; font-size: 12px; border: 1px solid currentColor; border-radius: 4px; padding: 0 5px; margin-left: 6px; }
  .limit { flex-direction: row; align-items: center; gap: 6px; }
  .limit input { width: 76px; padding: 3px 6px; }
  .dot { display: inline-block; width: 7px; height: 7px; border-radius: 50%; background: var(--accent); animation: pulse 1s infinite; margin-right: 4px; }
  @keyframes pulse { 50% { opacity: 0.3; } }
  .body { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .editor { position: relative; flex-shrink: 0; min-height: 80px; border-bottom: 1px solid var(--border); }
  .results { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .results .tabs { flex-shrink: 0; overflow-x: auto; }
  .count.err { color: var(--red); }
  .gridwrap { flex: 1; min-height: 0; }
  .banner { padding: 4px 12px; font-size: 12px; color: var(--yellow); background: color-mix(in srgb, var(--yellow) 8%, transparent); border-bottom: 1px solid var(--border); }
  .log { flex: 1; overflow: auto; padding: 8px 12px; font-size: 12px; user-select: text; -webkit-user-select: text; }
  .line { display: flex; gap: 10px; padding: 1px 0; white-space: pre-wrap; word-break: break-word; }
  .line .time { color: var(--faint); flex-shrink: 0; }
  .line.sql .text { color: var(--blue); }
  .line.error, .line.error .link { color: var(--red); }
  .link { background: none; border: none; padding: 0; text-align: left; font: inherit; text-decoration: underline dotted; white-space: pre-wrap; }
  .link:hover:not(:disabled) { background: none; }
  .hint { font-family: var(--sans); display: flex; flex-direction: column; gap: 4px; padding: 6px 0; }
  .hint kbd { color: var(--muted); }
  code { font-family: var(--mono); }
</style>
