<script lang="ts" module>
  import type { DiffChange, DiffKind } from './api'

  const KINDS: Record<DiffKind, string> = {
    schema: 'Schemas',
    table: 'Tables',
    view: 'Views',
    function: 'Functions',
    procedure: 'Procedures',
    trigger: 'Triggers',
  }

  /** What applying each kind of difference does to the target. */
  const CHANGES: Record<DiffChange, { sign: string; label: string }> = {
    add: { sign: '+', label: 'create' },
    modify: { sign: '~', label: 'alter' },
    remove: { sign: '−', label: 'drop' },
  }
</script>

<script lang="ts">
  import { tick } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { api, type Compared, type Difference, type Endpoint, type SyncFailure, type SyncScript } from './api'
  import DatabaseSelect from './DatabaseSelect.svelte'
  import DiffView from './DiffView.svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Resizer from './Resizer.svelte'
  import { forgetCompletions, openConsole, type CompareTab } from './tabs.svelte'
  import { attempt, endpointLabel, notify, profileById, server, ui, withPassword } from './ui.svelte'

  let { tab }: { tab: CompareTab } = $props()

  let result = $state.raw<Compared | null>(null)
  /** The two sides `result` is about; the selects may have moved on since. */
  let compared = $state.raw<{ source: Endpoint; target: Endpoint } | null>(null)
  let comparing = $state(false)
  const checked = new SvelteSet<string>()
  let current = $state<string | null>(null)
  let search = $state('')
  let show = $state<Record<DiffChange, boolean>>({ add: true, modify: true, remove: true })
  let listWidth = $state(Number(localStorage.getItem('compareListWidth')) || 320)
  let root: HTMLDivElement

  let script = $state.raw<SyncScript | null>(null)
  /** The second step: the script was read, now say yes once more. */
  let confirming = $state(false)
  let understood = $state(false)
  let applying = $state(false)
  let failure = $state.raw<SyncFailure | null>(null)

  const same = (a: Endpoint, b: Endpoint) => a.profile_id === b.profile_id && a.database === b.database
  const ready = $derived(!!tab.source.database && !!tab.target.database && !same(tab.source, tab.target))
  const stale = $derived(!!compared && !(same(compared.source, tab.source) && same(compared.target, tab.target)))
  const label = (d: Difference) => (d.kind === 'schema' ? d.schema : `${d.schema}.${d.name}`)

  const visible = $derived.by(() => {
    const q = search.trim().toLowerCase()
    return (result?.differences ?? []).filter((d) => show[d.change] && (!q || label(d).toLowerCase().includes(q)))
  })
  const allChecked = $derived(visible.length > 0 && visible.every((d) => checked.has(d.id)))
  const shown = $derived(result?.differences.find((d) => d.id === current) ?? null)
  const counts = $derived.by(() => {
    const c = { add: 0, modify: 0, remove: 0 }
    for (const d of result?.differences ?? []) c[d.change]++
    return c
  })
  const dangers = $derived(script?.warnings.filter((w) => w.level === 'danger') ?? [])
  const scriptText = $derived((script?.batches ?? []).join('\nGO\n') + '\n')

  function swap() {
    ;[tab.source, tab.target] = [tab.target, tab.source]
  }

  async function run() {
    if (!ready || comparing) return
    const sides = $state.snapshot({ source: tab.source, target: tab.target })
    comparing = true
    const r = await attempt(() => withPassword(() => api.compare(tab.id, sides.source, sides.target)))
    comparing = false
    if (!r) return
    result = r
    compared = sides
    checked.clear()
    // Dropping is opt-in: it's the one kind of change that can lose data outright.
    for (const d of r.differences) if (d.change !== 'remove') checked.add(d.id)
    current = r.differences.find((d) => d.id === current)?.id ?? r.differences[0]?.id ?? null
  }

  const check = (id: string, on: boolean) => (on ? checked.add(id) : checked.delete(id))

  async function preview() {
    const s = await attempt(() => api.compareScript(tab.id, [...checked]))
    if (!s) return
    failure = null
    confirming = false
    understood = false
    script = s
  }

  $effect(() => {
    if (failure) tick().then(() => document.querySelector('.batches pre.failed')?.scrollIntoView({ block: 'center' }))
  })

  function closeScript() {
    if (applying) return
    script = null
    confirming = false
  }

  async function execute() {
    if (!script || !compared || applying) return
    const { batches } = script
    confirming = false
    failure = null
    applying = true
    const failed = await attempt(() => withPassword(() => api.compareApply(tab.id, batches)))
    applying = false
    // Undefined: it never started, and the reason was shown.
    if (failed === undefined) return
    if (failed) {
      failure = failed
      return
    }
    script = null
    forgetCompletions(compared.target.profile_id)
    notify(`Applied to ${endpointLabel(compared.target)}.`)
    await run()
  }

  const resize = (x: number) => (listWidth = Math.max(220, Math.min(640, Math.round(x - root.getBoundingClientRect().left))))
</script>

{#snippet endpoint(side: Endpoint, title: string)}
  <span class="side">{title}</span>
  <select
    value={side.profile_id}
    title="{title} connection"
    onchange={(e) => ((side.profile_id = e.currentTarget.value), (side.database = ''))}
  >
    {#each ui.profiles as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
  </select>
  <DatabaseSelect
    profileId={side.profile_id}
    value={side.database}
    placeholder="(choose a database)"
    title="{title} database"
    onchange={(name) => (side.database = name)}
  />
{/snippet}

<div class="compare" bind:this={root}>
  <div class="toolbar">
    {@render endpoint(tab.source, 'Source')}
    <button class="ghost" title="Swap source and target" onclick={swap}><Icon name="swap" /></button>
    {@render endpoint(tab.target, 'Target')}
    <span class="sep"></span>
    <button class="primary" disabled={!ready || comparing} onclick={run}>
      {#if comparing}<span class="spin"><Icon name="refresh" size={14} /></span>{/if}
      Compare
    </button>
    <span class="grow"></span>
    {#if result}
      <button disabled={stale || !checked.size} title="Preview the script that updates the target" onclick={preview}>
        Update target… <span class="n">{checked.size}</span>
      </button>
    {/if}
  </div>

  {#if !result}
    <div class="blank muted">
      <Icon name="compare" size={38} />
      {#if comparing}
        <p>Reading both schemas…</p>
      {:else if same(tab.source, tab.target) && tab.source.database}
        <p>Source and target are the same database.</p>
      {:else}
        <p>
          {#if tab.target.database && !tab.source.database}
            Choose the source database to bring {tab.target.database} in line with, then press Compare.
          {:else}
            Choose the two databases and press Compare.
          {/if}
        </p>
        <p class="small">Tables, views, functions, procedures and triggers are compared. The target is the side that gets updated.</p>
      {/if}
    </div>
  {:else}
    {#if stale}
      <div class="banner">The databases chosen above have changed. These results are for {endpointLabel(compared!.source)} → {endpointLabel(compared!.target)}; compare again to update the target.</div>
    {/if}
    <div class="body">
      <div class="list" style:width="{listWidth}px">
        <div class="filters">
          <input bind:value={search} placeholder="Filter" spellcheck="false" onkeydown={(e) => e.key === 'Escape' && (search = '')} />
          {#each ['add', 'modify', 'remove'] as const as c (c)}
            <button class="chip {c}" class:off={!show[c]} title="{show[c] ? 'Hide' : 'Show'} objects to {CHANGES[c].label}" onclick={() => (show[c] = !show[c])}>
              {CHANGES[c].sign}{counts[c]}
            </button>
          {/each}
        </div>
        <label class="check all">
          <input
            type="checkbox"
            checked={allChecked}
            disabled={!visible.length}
            onchange={(e) => visible.forEach((d) => check(d.id, e.currentTarget.checked))}
          />
          <span class="muted">{result.differences.length} different · {result.identical} identical</span>
        </label>
        <div class="items">
          {#each visible as d, i (d.id)}
            {#if d.kind !== visible[i - 1]?.kind}<div class="group">{KINDS[d.kind]}</div>{/if}
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div class="item" class:selected={current === d.id} role="option" aria-selected={current === d.id} tabindex="-1" onclick={() => (current = d.id)}>
              <input
                type="checkbox"
                checked={checked.has(d.id)}
                title="Include in the update"
                onclick={(e) => e.stopPropagation()}
                onchange={(e) => check(d.id, e.currentTarget.checked)}
              />
              <span class="sign {d.change}" title="Would {CHANGES[d.change].label} it in the target">{CHANGES[d.change].sign}</span>
              <span class="name" title={label(d)}>{label(d)}</span>
            </div>
          {:else}
            <div class="none muted">{result.differences.length ? 'Nothing matches the filter.' : 'The schemas are identical.'}</div>
          {/each}
        </div>
        <Resizer axis="x" ondrag={resize} onend={() => localStorage.setItem('compareListWidth', String(listWidth))} />
      </div>

      <div class="detail">
        {#if shown && compared}
          <div class="heads">
            <div><span class="side">Source</span> {endpointLabel(compared.source)}{#if !shown.source}<span class="absent">not there</span>{/if}</div>
            <div><span class="side">Target</span> {endpointLabel(compared.target)}{#if !shown.target}<span class="absent">not there</span>{/if}</div>
          </div>
          <div class="view">
            {#key shown.id}
              <DiffView source={shown.source} target={shown.target} />
            {/key}
          </div>
        {:else}
          <div class="blank muted"><p>{result.differences.length ? 'Select an object to see how it differs.' : 'Nothing to update.'}</p></div>
        {/if}
      </div>
    </div>
  {/if}
</div>

{#if script && compared}
  {@const p = profileById(compared.target.profile_id)}
  <Modal onclose={closeScript}>
    <div class="dialog script">
      {#if !confirming}
        <div class="title">Update {endpointLabel(compared.target)}</div>
        {#if script.batches.length}
          <div class="muted small">
            {script.batches.length} batches, run as one transaction: if any of them fails, everything is rolled back and the target stays as it is.
          </div>
        {:else}
          <div class="muted small">Nothing in the selection can be scripted.</div>
        {/if}
        {#if failure}
          <div class="failure">
            <b>{failure.batch === null ? 'The transaction failed' : `Batch ${failure.batch + 1} failed`}:</b>
            {failure.message}
            <div>
              {failure.rolled_back
                ? 'Everything was rolled back. The target is unchanged.'
                : 'The connection was lost. SQL Server rolls back a transaction that was not committed, but check the target.'}
            </div>
          </div>
        {/if}
        {#if script.warnings.length}
          <div class="warnings">
            {#each script.warnings as w, i (i)}
              <div class="warning {w.level}"><Icon name="warning" size={14} /><span><b>{w.object}</b> {w.text}</span></div>
            {/each}
          </div>
        {/if}
        <div class="batches mono">
          {#each script.batches as b, i (i)}
            {#if i}<div class="go">GO</div>{/if}
            <pre class:failed={failure?.batch === i}>{b}</pre>
          {/each}
        </div>
        <div class="actions">
          <button class="ghost" disabled={!script.batches.length} onclick={() => navigator.clipboard.writeText(scriptText)}>Copy</button>
          <button
            class="ghost"
            disabled={!script.batches.length || applying}
            title="Open the script in a console on the target, to edit and run it yourself"
            onclick={() => {
              openConsole(compared!.target.profile_id, compared!.target.database, scriptText)
              script = null
            }}>Open in console</button
          >
          <span class="grow"></span>
          {#if applying}
            <span class="muted"><span class="spin inline"><Icon name="refresh" size={13} /></span> Running…</span>
            <button onclick={() => api.cancel(tab.id)}>Cancel</button>
          {:else}
            <button class="ghost" onclick={closeScript}>Close</button>
            <button class="primary" disabled={!script.batches.length} onclick={() => ((understood = false), (confirming = true))}>
              Execute on target…
            </button>
          {/if}
        </div>
      {:else}
        <div class="title">Run this on {compared.target.database}?</div>
        <div class="where">
          <div><span class="muted">Connection</span> <b style:color={p?.color ?? undefined}>{p?.name}</b></div>
          <div><span class="muted">Server</span> {p ? server(p) : ''}</div>
          <div><span class="muted">Database</span> <b>{compared.target.database}</b></div>
          <div><span class="muted">Script</span> {script.batches.length} batches in one transaction</div>
        </div>
        {#if dangers.length}
          <div class="warnings">
            {#each dangers as w, i (i)}
              <div class="warning danger"><Icon name="warning" size={14} /><span><b>{w.object}</b> {w.text}</span></div>
            {/each}
          </div>
          <label class="check"><input type="checkbox" bind:checked={understood} /> I understand that this data is lost and can't be brought back.</label>
        {:else}
          <div class="muted small">The schema of this database is changed right away. Nothing in the script drops a table or a column.</div>
        {/if}
        <div class="actions">
          <button class="ghost" onclick={() => (confirming = false)}>Back to the script</button>
          <span class="grow"></span>
          <button class="execute" disabled={dangers.length > 0 && !understood} onclick={execute}>Yes, execute on {compared.target.database}</button>
        </div>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .compare { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .toolbar { gap: 6px; }
  .toolbar :global(select) { max-width: 190px; }
  .side { font-size: 11px; font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase; color: var(--muted); margin: 0 2px 0 4px; }
  .toolbar button { display: flex; align-items: center; gap: 6px; }
  .n { font-size: 11px; background: var(--hover); border-radius: 8px; padding: 0 6px; }
  .blank { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; text-align: center; padding: 24px; }
  .blank p { margin: 0; max-width: 460px; }
  .small { font-size: 12px; }
  .body { flex: 1; min-height: 0; display: flex; }
  .list { position: relative; flex-shrink: 0; display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--border); background: var(--panel); }
  .filters { display: flex; gap: 4px; padding: 8px 8px 4px; }
  .filters input { flex: 1; font-size: 12px; padding: 4px 8px; }
  .chip { padding: 2px 7px; font-size: 12px; font-family: var(--mono); }
  .chip.off { opacity: 0.4; }
  .add { color: var(--green); }
  .modify { color: var(--yellow); }
  .remove { color: var(--red); }
  .all { padding: 4px 12px 6px; font-size: 12px; border-bottom: 1px solid var(--border); }
  .items { flex: 1; overflow: auto; padding-bottom: 12px; }
  .group { padding: 10px 12px 3px; font-size: 11px; font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase; color: var(--faint); }
  .item { display: flex; align-items: center; gap: 7px; height: 25px; padding: 0 8px; margin: 0 4px; border-radius: 4px; cursor: default; white-space: nowrap; outline: none; }
  .item:hover { background: var(--panel-2); }
  .item.selected { background: color-mix(in srgb, var(--accent) 20%, transparent); }
  .sign { font-family: var(--mono); font-weight: 700; width: 10px; text-align: center; }
  .name { overflow: hidden; text-overflow: ellipsis; }
  .none { padding: 16px 12px; font-size: 12px; }
  .detail { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .heads { display: flex; border-bottom: 1px solid var(--border); background: var(--panel); flex-shrink: 0; }
  .heads > div { flex: 1; min-width: 0; padding: 5px 10px; font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .absent { margin-left: 8px; color: var(--faint); font-style: italic; }
  .view { flex: 1; min-height: 0; }

  .script { width: min(900px, 92vw); max-height: 86vh; padding: 16px; display: flex; flex-direction: column; gap: 10px; }
  .title { font-weight: 600; font-size: 14px; }
  .batches { flex: 1; min-height: 80px; overflow: auto; padding: 10px; background: var(--bg); border: 1px solid var(--border); border-radius: 5px; font-size: 12px; user-select: text; -webkit-user-select: text; }
  .batches pre { margin: 0; font: inherit; white-space: pre-wrap; word-break: break-word; }
  .batches pre.failed { background: color-mix(in srgb, var(--red) 16%, transparent); box-shadow: -3px 0 0 var(--red); }
  .go { color: var(--faint); }
  .warnings { display: flex; flex-direction: column; gap: 3px; max-height: 24vh; overflow: auto; flex-shrink: 0; }
  .warning { display: flex; gap: 7px; align-items: flex-start; font-size: 12px; color: var(--yellow); user-select: text; -webkit-user-select: text; }
  .warning.danger { color: var(--red); }
  .warning :global(svg) { margin-top: 2px; }
  .warning b { font-weight: 600; margin-right: 4px; }
  .failure { padding: 8px 10px; font-size: 12px; color: var(--red); background: color-mix(in srgb, var(--red) 10%, transparent); border: 1px solid color-mix(in srgb, var(--red) 40%, transparent); border-radius: 5px; white-space: pre-wrap; word-break: break-word; user-select: text; -webkit-user-select: text; }
  .failure div { margin-top: 4px; color: var(--text); }
  .where { display: grid; gap: 4px; padding: 10px 12px; background: var(--bg); border: 1px solid var(--border); border-radius: 5px; }
  .where .muted { display: inline-block; width: 90px; }
  .actions { display: flex; align-items: center; gap: 8px; }
  .actions .grow { flex: 1; }
  .execute { background: var(--red); border-color: var(--red); color: #1f0b0c; font-weight: 600; }
  .execute:hover:not(:disabled) { background: #f58b91; }
  .inline { display: inline-block; vertical-align: -2px; }
</style>
