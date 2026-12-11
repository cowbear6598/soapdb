<script lang="ts" module>
  import type { IconName } from './Icon.svelte'
  import type { DbObject, ObjectKind, TableRef } from './api'

  type Kind = 'profile' | 'database' | 'schema' | 'folder' | ObjectKind | 'column' | 'index' | 'fk' | 'group'

  export interface TNode {
    key: string
    kind: Kind
    label: string
    detail?: string
    profileId: string
    database?: string
    /** For tables, views and routines. */
    object?: TableRef & { kind: ObjectKind }
    /** Leaves never expand. */
    leaf?: boolean
    disabled?: boolean
    pk?: boolean
  }

  const ICONS: Record<Kind, IconName> = {
    profile: 'server',
    database: 'database',
    schema: 'schema',
    folder: 'folder',
    group: 'folder',
    table: 'table',
    view: 'view',
    procedure: 'routine',
    function: 'routine',
    column: 'column',
    index: 'index',
    fk: 'link',
  }

  const FOLDERS: [ObjectKind, string][] = [
    ['table', 'tables'],
    ['view', 'views'],
    ['procedure', 'procedures'],
    ['function', 'functions'],
  ]

  export type { DbObject }
</script>

<script lang="ts">
  import { onMount } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { confirm } from '@tauri-apps/plugin-dialog'
  import { api, onConnection, qualified, quote, type Link, type Profile } from './api'
  import ContextMenu from './ContextMenu.svelte'
  import Icon from './Icon.svelte'
  import { closeProfileTabs, forgetCompletions, openCompare, openConsole, openTable } from './tabs.svelte'
  import { attempt, notify, profileById, ui, withPassword } from './ui.svelte'

  let { onedit }: { onedit: (p: Profile | null) => void } = $props()

  let children = $state<Record<string, TNode[]>>({})
  let errors = $state<Record<string, string>>({})
  const expanded = new SvelteSet<string>()
  const loading = new SvelteSet<string>()
  let selected = $state<string | null>(null)
  let search = $state('')
  let menu = $state<{ x: number; y: number; node: TNode } | null>(null)
  let listEl: HTMLDivElement

  const roots = $derived<TNode[]>(
    ui.profiles.map((p) => ({ key: `p:${p.id}`, kind: 'profile', label: p.name, detail: p.host, profileId: p.id })),
  )
  /** By connection id, as the backend last reported it; absent while it has no session. */
  let links = $state<Record<string, Link>>({})

  onMount(() => {
    const stop = onConnection((id, link) => {
      if (link) return void (links[id] = link)
      delete links[id]
      const key = `p:${id}`
      dropBelow(key)
      expanded.delete(key)
      forgetCompletions(id)
    })
    return () => void stop.then((f) => f())
  })

  interface Row {
    node: TNode
    depth: number
  }

  const visible = $derived.by<Row[]>(() => {
    const out: Row[] = []
    const q = search.trim().toLowerCase()
    const matches = (n: TNode): boolean =>
      n.label.toLowerCase().includes(q) || (children[n.key] ?? []).some(matches)
    const walk = (nodes: TNode[], depth: number) => {
      for (const node of nodes) {
        if (q && depth > 0 && !matches(node)) continue
        out.push({ node, depth })
        const open = q ? !!children[node.key] && (depth === 0 ? expanded.has(node.key) : true) : expanded.has(node.key)
        if (open && children[node.key]) walk(children[node.key], depth + 1)
      }
    }
    walk(roots, 0)
    return out
  })


  async function load(node: TNode) {
    loading.add(node.key)
    delete errors[node.key]
    try {
      const kids = await loaders(node)
      if (kids) children[node.key] = kids
      else expanded.delete(node.key)
    } catch (e) {
      errors[node.key] = String(e)
    } finally {
      loading.delete(node.key)
    }
  }

  /** Children of `node`; undefined when the user cancelled the password prompt. */
  async function loaders(node: TNode): Promise<TNode[] | undefined> {
    const pid = node.profileId
    if (node.kind === 'profile') {
      const dbs = await withPassword(() => api.connect(pid))
      return dbs?.map((d) => ({
        key: `${node.key}/d:${d.name}`,
        kind: 'database' as const,
        label: d.name,
        profileId: pid,
        database: d.name,
        disabled: !d.available,
        leaf: !d.available,
      }))
    }
    if (node.kind === 'database') {
      const db = node.database!
      const r = await withPassword(() => api.objects(pid, db))
      if (!r) return
      const schemas = r.schemas.filter((s) => s === 'dbo' || r.objects.some((o) => o.schema === s))
      return schemas.map((schema) => {
        const key = `${node.key}/s:${schema}`
        const objects = r.objects.filter((o) => o.schema === schema)
        const folders: TNode[] = []
        for (const [kind, label] of FOLDERS) {
          const list = objects.filter((o) => o.kind === kind)
          if (!list.length) continue
          const fkey = `${key}/f:${kind}`
          folders.push({ key: fkey, kind: 'folder', label, detail: String(list.length), profileId: pid, database: db })
          children[fkey] = list.map((o) => ({
            key: `${fkey}/o:${o.name}`,
            kind: o.kind,
            label: o.name,
            profileId: pid,
            database: db,
            object: { database: db, schema: o.schema, name: o.name, kind: o.kind },
            leaf: o.kind === 'procedure' || o.kind === 'function',
          }))
        }
        children[key] = folders
        return { key, kind: 'schema' as const, label: schema, profileId: pid, database: db, detail: objects.length ? undefined : 'empty' }
      })
    }
    if (node.kind === 'table' || node.kind === 'view') {
      const t = node.object!
      const cols = await withPassword(() => api.columns(pid, t))
      if (!cols) return
      const out: TNode[] = cols.map((c) => ({
        key: `${node.key}/c:${c.name}`,
        kind: 'column',
        label: c.name,
        detail: [c.data_type, !c.nullable && 'not null', c.identity && 'identity', c.computed && 'computed'].filter(Boolean).join(' · '),
        profileId: pid,
        leaf: true,
        pk: c.primary_key !== null,
      }))
      if (node.kind === 'table') {
        const [idx, fks] = await Promise.all([api.indexes(pid, t), api.foreignKeys(pid, t)])
        if (idx.length) {
          const key = `${node.key}/g:idx`
          out.push({ key, kind: 'group', label: 'keys & indexes', detail: String(idx.length), profileId: pid })
          children[key] = idx.map((i) => ({
            key: `${key}/${i.name}`,
            kind: 'index',
            label: i.name,
            detail: `(${i.columns.join(', ')})${i.primary_key ? ' · primary key' : i.unique ? ' · unique' : ''}${i.clustered ? ' · clustered' : ''}`,
            profileId: pid,
            leaf: true,
            pk: i.primary_key,
          }))
        }
        if (fks.length) {
          const key = `${node.key}/g:fk`
          out.push({ key, kind: 'group', label: 'foreign keys', detail: String(fks.length), profileId: pid })
          children[key] = fks.map((f) => ({
            key: `${key}/${f.name}`,
            kind: 'fk',
            label: f.name,
            detail: `(${f.columns.join(', ')}) → ${f.ref_schema}.${f.ref_table}(${f.ref_columns.join(', ')})`,
            profileId: pid,
            leaf: true,
          }))
        }
      }
      return out
    }
    return children[node.key] ?? []
  }

  function toggle(node: TNode) {
    if (node.leaf || node.disabled) return
    if (expanded.has(node.key)) {
      expanded.delete(node.key)
      return
    }
    expanded.add(node.key)
    if (!children[node.key] && !loading.has(node.key)) load(node)
  }

  function dropBelow(key: string) {
    for (const k of Object.keys(children)) if (k === key || k.startsWith(key + '/')) delete children[k]
    for (const k of [...expanded]) if (k.startsWith(key + '/')) expanded.delete(k)
  }

  /** Reloads the nearest loadable ancestor (schemas and folders come with their database). */
  function refresh(node: TNode) {
    let target = node
    if (node.kind === 'schema' || node.kind === 'folder' || node.kind === 'procedure' || node.kind === 'function') {
      target = visible.find((r) => r.node.kind === 'database' && node.key.startsWith(r.node.key + '/'))?.node ?? node
    }
    if (target.kind === 'database' || target.kind === 'profile') forgetCompletions(target.profileId)
    dropBelow(target.key)
    expanded.add(target.key)
    load(target)
  }

  async function remove(p: Profile) {
    if (!(await confirm(`Delete the connection “${p.name}”? Its saved password and open tabs are removed too.`, { title: 'soapdb', kind: 'warning' })))
      return
    closeProfileTabs(p.id)
    await attempt(async () => {
      await api.deleteProfile(p.id)
      ui.profiles = ui.profiles.filter((x) => x.id !== p.id)
    })
  }

  async function duplicate(p: Profile) {
    await attempt(async () => {
      const copy = await api.saveProfile({ ...p, id: '', name: `${p.name} copy`, save_password: false }, null)
      ui.profiles = [...ui.profiles, copy]
    })
  }

  const dbOf = (n: TNode) => n.database ?? profileById(n.profileId)?.database ?? null

  async function showDefinition(n: TNode) {
    const o = n.object!
    const def = await attempt(() => withPassword(() => api.definition(n.profileId, o)))
    if (def === undefined) return
    if (def === null) return notify('No definition available (the module may be encrypted).', true)
    // CREATE OR ALTER makes the definition runnable as-is after editing.
    const text = def.replace(/^(\s*(?:--[^\n]*\n|\/\*[\s\S]*?\*\/|\s)*)CREATE\s+/i, '$1CREATE OR ALTER ')
    openConsole(n.profileId, o.database, text.trimEnd() + '\n')
  }

  async function routineTemplate(n: TNode) {
    const o = n.object!
    const sql = o.kind === 'procedure' ? `EXEC ${qualified(o)} ;` : `SELECT ${qualified(o)}();`
    openConsole(n.profileId, o.database, sql + '\n')
  }

  function open(n: TNode) {
    if (n.kind === 'table' || n.kind === 'view') openTable(n.profileId, n.object!)
    else if (n.kind === 'procedure' || n.kind === 'function') showDefinition(n)
    else toggle(n)
  }

  function keydown(e: KeyboardEvent) {
    const i = visible.findIndex((r) => r.node.key === selected)
    const cur = visible[i]?.node
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const next = visible[Math.max(0, Math.min(visible.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)))]
      if (next) select(next.node.key)
    } else if (!cur) {
      return
    } else if (e.key === 'ArrowRight') {
      e.preventDefault()
      if (!expanded.has(cur.key)) toggle(cur)
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault()
      if (expanded.has(cur.key)) expanded.delete(cur.key)
      else {
        const parent = visible.slice(0, i).reverse().find((r) => r.depth < visible[i].depth)
        if (parent) select(parent.node.key)
      }
    } else if (e.key === 'Enter') {
      e.preventDefault()
      open(cur)
    }
  }

  function select(key: string) {
    selected = key
    queueMicrotask(() => listEl.querySelector('.item.selected')?.scrollIntoView({ block: 'nearest' }))
  }

  function context(e: MouseEvent, node: TNode) {
    e.preventDefault()
    selected = node.key
    menu = { x: e.clientX, y: e.clientY, node }
  }

  /** New console for the selected node, or the first connection. */
  export function newConsole() {
    const n = visible.find((r) => r.node.key === selected)?.node ?? roots[0]
    if (!n) return onedit(null)
    openConsole(n.profileId, dbOf(n))
  }

  export function focusSearch() {
    ;(listEl.parentElement?.querySelector('input.search') as HTMLInputElement | null)?.focus()
  }

  const copy = (text: string) => navigator.clipboard.writeText(text)
</script>

<div class="explorer">
  <div class="head">
    <span class="title">Database Explorer</span>
    <button class="ghost" title="New connection" onclick={() => onedit(null)}><Icon name="plus" /></button>
    <button class="ghost" title="New console" onclick={newConsole}><Icon name="console" /></button>
    <button
      class="ghost"
      title="Refresh"
      onclick={() => {
        const n = visible.find((r) => r.node.key === selected)?.node
        if (n) refresh(n)
      }}><Icon name="refresh" /></button
    >
  </div>
  <div class="searchbox">
    <input class="search" bind:value={search} placeholder="Filter loaded objects" spellcheck="false" onkeydown={(e) => e.key === 'Escape' && (search = '')} />
  </div>
  <div class="list" bind:this={listEl} tabindex="0" role="tree" onkeydown={keydown}>
    {#each visible as { node, depth } (node.key)}
      {@const p = node.kind === 'profile' ? profileById(node.profileId) : null}
      <div
        class="item k-{node.kind}"
        class:selected={selected === node.key}
        class:disabled={node.disabled}
        style:padding-left="{4 + depth * 14}px"
        role="treeitem"
        aria-selected={selected === node.key}
        aria-expanded={node.leaf ? undefined : expanded.has(node.key)}
        tabindex="-1"
        onclick={() => select(node.key)}
        ondblclick={() => open(node)}
        oncontextmenu={(e) => context(e, node)}
        onkeydown={() => {}}
      >
        <span
          class="chevron"
          class:open={expanded.has(node.key)}
          class:hidden={node.leaf}
          role="button"
          tabindex="-1"
          onclick={(e) => (e.stopPropagation(), select(node.key), toggle(node))}
          onkeydown={() => {}}
        >
          {#if loading.has(node.key)}<span class="spin"><Icon name="refresh" size={12} /></span>{:else}<Icon name="chevron" size={12} />{/if}
        </span>
        <span class="icon" class:pk={node.pk} style:color={p?.color ?? undefined}>
          <Icon name={node.pk ? 'key' : ICONS[node.kind]} size={14} />
        </span>
        <span class="label">{node.label}</span>
        {#if node.kind === 'profile' && links[node.profileId]}
          {@const lost = links[node.profileId] === 'lost'}
          <span class="live" class:lost title={lost ? 'Connection lost' : 'Connected'}></span>
        {/if}
        {#if node.detail}<span class="detail">{node.detail}</span>{/if}
      </div>
      {#if errors[node.key] && expanded.has(node.key)}
        <div class="error" style:padding-left="{22 + (depth + 1) * 14}px">{errors[node.key]}</div>
      {/if}
    {:else}
      <div class="empty">
        <p class="muted">No connections yet.</p>
        <button class="primary" onclick={() => onedit(null)}>New SQL Server connection</button>
      </div>
    {/each}
  </div>
</div>

{#if menu}
  {@const n = menu.node}
  {@const p = profileById(n.profileId)}
  <ContextMenu x={menu.x} y={menu.y} onclose={() => (menu = null)}>
    {#if n.kind === 'table' || n.kind === 'view'}
      <button onclick={() => openTable(n.profileId, n.object!)}>Open data</button>
      <button onclick={() => openConsole(n.profileId, n.object!.database, `SELECT TOP 100 *\nFROM ${qualified(n.object!)};\n`)}>
        New console with SELECT
      </button>
      {#if n.kind === 'view'}<button onclick={() => showDefinition(n)}>Show definition</button>{/if}
      <button onclick={() => copy(qualified(n.object!))}>Copy qualified name</button>
      <hr />
      <button onclick={() => refresh(n)}>Refresh</button>
    {:else if n.kind === 'procedure' || n.kind === 'function'}
      <button onclick={() => showDefinition(n)}>Show definition</button>
      <button onclick={() => routineTemplate(n)}>New console with {n.kind === 'procedure' ? 'EXEC' : 'SELECT'}</button>
      <button onclick={() => copy(qualified(n.object!))}>Copy qualified name</button>
    {:else if n.kind === 'profile' && p}
      <button onclick={() => openConsole(p.id, p.database)}>New console</button>
      <button onclick={() => openCompare({ profile_id: p.id, database: p.database ?? '' })}>Compare schema…</button>
      <button onclick={() => refresh(n)}>{links[p.id] ? 'Refresh' : 'Connect'}</button>
      {#if links[p.id]}<button onclick={() => attempt(() => api.disconnect(p.id))}>Disconnect</button>{/if}
      <hr />
      <button onclick={() => onedit(p)}>Edit connection…</button>
      <button onclick={() => duplicate(p)}>Duplicate</button>
      <button class="danger" onclick={() => remove(p)}>Delete</button>
    {:else if n.kind === 'database'}
      <button onclick={() => openConsole(n.profileId, n.database!)}>New console</button>
      <button onclick={() => openCompare({ profile_id: n.profileId, database: n.database! })}>Compare schema…</button>
      <button onclick={() => copy(quote(n.database!))}>Copy name</button>
      <button onclick={() => refresh(n)}>Refresh</button>
    {:else}
      <button onclick={() => openConsole(n.profileId, dbOf(n))}>New console</button>
      <button onclick={() => copy(n.label)}>Copy name</button>
      {#if !n.leaf}<button onclick={() => refresh(n)}>Refresh</button>{/if}
    {/if}
  </ContextMenu>
{/if}

<style>
  .explorer { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .head { display: flex; align-items: center; gap: 2px; padding: 6px 6px 6px 12px; }
  .head .title { flex: 1; font-size: 11px; font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase; color: var(--muted); }
  .head button { padding: 4px; }
  .searchbox { padding: 0 8px 6px; }
  .searchbox input { width: 100%; font-size: 12px; padding: 4px 8px; }
  .list { flex: 1; overflow: auto; outline: none; padding-bottom: 12px; }
  .item { display: flex; align-items: center; gap: 4px; height: 24px; padding-right: 8px; cursor: default; white-space: nowrap; border-radius: 4px; margin: 0 4px; }
  .item:hover { background: var(--panel-2); }
  .item.selected { background: var(--hover); }
  .list:focus .item.selected { background: color-mix(in srgb, var(--accent) 20%, transparent); }
  .item.disabled { opacity: 0.45; }
  .chevron { color: var(--faint); display: flex; width: 14px; justify-content: center; transition: transform 0.1s; }
  .chevron.open { transform: rotate(90deg); }
  .chevron.hidden { visibility: hidden; }
  .icon { display: flex; color: var(--muted); }
  .k-database .icon { color: var(--yellow); }
  .k-table .icon { color: var(--blue); }
  .k-view .icon { color: var(--purple); }
  .k-procedure .icon, .k-function .icon { color: var(--green); }
  .k-schema .icon { color: var(--accent); }
  .icon.pk { color: var(--yellow) !important; }
  .label { overflow: hidden; text-overflow: ellipsis; }
  .k-profile .label { font-weight: 600; }
  .detail { color: var(--faint); font-size: 11.5px; overflow: hidden; text-overflow: ellipsis; margin-left: 4px; }
  .live { width: 6px; height: 6px; border-radius: 50%; background: var(--green); flex-shrink: 0; }
  .live.lost { background: var(--red); }
  .error { color: var(--red); font-size: 11.5px; padding: 2px 8px 4px; white-space: pre-wrap; word-break: break-word; user-select: text; -webkit-user-select: text; }
  .empty { padding: 24px 16px; text-align: center; display: flex; flex-direction: column; gap: 8px; align-items: center; }
</style>
