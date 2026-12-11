<script lang="ts">
  import { onMount } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { api, type Profile } from './lib/api'
  import ConnectionDialog, { newProfile } from './lib/ConnectionDialog.svelte'
  import Compare from './lib/Compare.svelte'
  import Console from './lib/Console.svelte'
  import Explorer from './lib/Explorer.svelte'
  import Icon from './lib/Icon.svelte'
  import { hotkey, KEYS, pressed } from './lib/keys'
  import Prompt from './lib/Prompt.svelte'
  import Resizer from './lib/Resizer.svelte'
  import TableView from './lib/TableView.svelte'
  import { activate, closeTab, moveTab, profilesOf, restore, tabs, titleOf, type Tab } from './lib/tabs.svelte'
  import { endpointLabel, notify, profileById, ui } from './lib/ui.svelte'
  import UpdateDialog from './lib/UpdateDialog.svelte'
  import { checkForUpdate, startUpdater, updater, version } from './lib/updater.svelte'

  let explorer = $state<Explorer>()
  let editing = $state<Profile | null>(null)
  let sidebarWidth = $state(Number(localStorage.getItem('sidebarWidth')) || 290)
  let ready = $state(false)
  const seen = new SvelteSet<string>()
  $effect(() => {
    if (tabs.active) seen.add(tabs.active)
  })

  // Views keep an order of their own: moving one in the DOM would lose its scroll positions.
  const views = $derived(tabs.list.toSorted((a, b) => (a.id < b.id ? -1 : 1)))

  onMount(startUpdater)

  onMount(async () => {
    try {
      ui.profiles = await api.listProfiles()
    } catch (e) {
      notify(String(e), true)
    }
    restore()
    // Tabs whose connection was deleted elsewhere can't work.
    for (const t of tabs.list.filter((t) => !profilesOf(t).every(profileById))) closeTab(t.id)
    ready = true
  })

  function saved(p: Profile) {
    const i = ui.profiles.findIndex((x) => x.id === p.id)
    if (i === -1) ui.profiles = [...ui.profiles, p]
    else ui.profiles[i] = p
    editing = null
  }

  function hint(t: Tab) {
    if (t.kind === 'compare') return `${endpointLabel(t.source)} → ${endpointLabel(t.target)}`
    const name = profileById(t.profileId)?.name ?? ''
    if (t.kind === 'console') return `${name} · ${t.database ?? ''}`
    return `${name} · ${t.table.database}.${t.table.schema}.${t.table.name}`
  }

  const resize = (x: number) => (sidebarWidth = Math.max(200, Math.min(600, Math.round(x))))

  function keydown(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey
    if (pressed(e, KEYS.newConsole)) {
      e.preventDefault()
      explorer?.newConsole()
    } else if (mod && e.altKey && e.key.toLowerCase() === 'f') {
      e.preventDefault()
      explorer?.focusSearch()
    } else if (mod && /^[1-9]$/.test(e.key)) {
      const t = tabs.list[Number(e.key) - 1]
      if (t) {
        e.preventDefault()
        activate(t.id)
      }
    }
  }

  let tabbar = $state<HTMLDivElement>()
  let dragging = $state<string | null>(null)

  // Listens on the window, not with pointer capture: a tab loses its capture when a swap moves it in the DOM.
  function dragTab(e: PointerEvent, id: string) {
    if (e.button !== 0 || (e.target as Element).closest('.close')) return
    const startX = e.clientX
    const middle = (el: Element) => {
      const r = el.getBoundingClientRect()
      return r.left + r.width / 2
    }
    const move = (m: PointerEvent) => {
      if (!dragging && Math.abs(m.clientX - startX) < 5) return
      const i = tabs.list.findIndex((t) => t.id === id)
      if (i === -1 || !tabbar) return
      dragging = id
      const els = tabbar.children
      if (i > 0 && m.clientX < middle(els[i - 1])) moveTab(i, i - 1)
      else if (i < els.length - 1 && m.clientX > middle(els[i + 1])) moveTab(i, i + 1)
    }
    const done = new AbortController()
    const end = () => {
      dragging = null
      done.abort()
    }
    addEventListener('pointermove', move, done)
    addEventListener('pointerup', end, done)
    addEventListener('pointercancel', end, done)
  }

  function middleClose(e: MouseEvent, id: string) {
    if (e.button === 1) {
      e.preventDefault()
      closeTab(id)
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="app">
  <aside style:width="{sidebarWidth}px">
    <div class="explorer">
      <Explorer bind:this={explorer} onedit={(p) => (editing = p ?? newProfile())} />
    </div>
    <div class="foot">
      {#await version then v}<span class="version mono" title="soapdb version">v{v}</span>{/await}
      {#if updater.available}
        <button class="primary" title="Update and restart" onclick={() => (updater.open = true)}>Update to {updater.available.version}</button>
      {:else}
        <button class="ghost" disabled={updater.checking} onclick={() => checkForUpdate(true)}>
          <span class:spin={updater.checking}><Icon name="refresh" size={13} /></span>Check for updates
        </button>
      {/if}
    </div>
    <Resizer axis="x" ondrag={resize} onend={() => localStorage.setItem('sidebarWidth', String(sidebarWidth))} />
  </aside>

  <main>
    {#if tabs.list.length}
      <div class="tabbar" bind:this={tabbar}>
        {#each tabs.list as t (t.id)}
          {@const p = profileById(profilesOf(t)[0])}
          <div
            class="tab"
            class:active={tabs.active === t.id}
            class:dragging={dragging === t.id}
            style:--c={p?.color ?? 'transparent'}
            role="tab"
            tabindex="0"
            aria-selected={tabs.active === t.id}
            title={hint(t)}
            onclick={() => activate(t.id)}
            onpointerdown={(e) => dragTab(e, t.id)}
            onauxclick={(e) => middleClose(e, t.id)}
            onkeydown={(e) => e.key === 'Enter' && activate(t.id)}
          >
            <Icon name={t.kind} size={14} />
            <span class="tname">{titleOf(t)}</span>
            {#if t.kind !== 'compare' && p}<span class="tconn">({p.name})</span>{/if}
            {#if t.kind === 'console' && t.database}<span class="tdb">{t.database}</span>{/if}
            <button class="ghost close" title="Close" onclick={(e) => (e.stopPropagation(), closeTab(t.id))}><Icon name="x" size={13} /></button>
          </div>
        {/each}
      </div>
      <div class="views">
        {#each views as t (t.id)}
          <div class="view" class:hidden={tabs.active !== t.id}>
            {#if !seen.has(t.id)}
              <!-- Restored tabs mount when first opened, so startup doesn't connect and query for each. -->
            {:else if t.kind === 'console'}
              <Console tab={t} active={tabs.active === t.id} />
            {:else if t.kind === 'table'}
              <TableView tab={t} active={tabs.active === t.id} />
            {:else}
              <Compare tab={t} />
            {/if}
          </div>
        {/each}
      </div>
    {:else if ready}
      <div class="welcome">
        <div class="logo"><Icon name="database" size={42} /></div>
        <h1>soapdb</h1>
        <p class="muted">A SQL Server client in the spirit of Rider's database tools.</p>
        <div class="keys muted">
          <div><kbd>{hotkey(KEYS.run)}</kbd> run statement at caret</div>
          <div><kbd>{hotkey(KEYS.runAll)}</kbd> run whole script</div>
          <div><kbd>{hotkey(KEYS.newConsole)}</kbd> new console</div>
          <div>double-click a table to browse and edit it</div>
        </div>
        {#if !ui.profiles.length}
          <button class="primary" onclick={() => (editing = newProfile())}>New SQL Server connection</button>
        {:else}
          <button class="primary" onclick={() => explorer?.newConsole()}>New console</button>
        {/if}
      </div>
    {/if}
  </main>
</div>

{#if editing}
  <ConnectionDialog profile={editing} onclose={() => (editing = null)} onsaved={saved} />
{/if}

{#if ui.prompt}
  {@const p = ui.prompt}
  <Prompt
    title={p.title}
    detail={p.detail}
    placeholder={p.placeholder}
    password={p.password}
    onresult={(v) => {
      ui.prompt = null
      p.resolve(v)
    }}
  />
{/if}

{#if updater.open && updater.available}
  <UpdateDialog update={updater.available} />
{/if}

{#if ui.toast}
  <div class="toast" class:error={ui.toast.error} role="status">
    <span>{ui.toast.text}</span>
    <button class="ghost" onclick={() => (ui.toast = null)}><Icon name="x" size={13} /></button>
  </div>
{/if}

<style>
  .app { display: flex; height: 100%; }
  aside {
    position: relative; flex-shrink: 0; background: var(--panel); border-right: 1px solid var(--border); min-width: 0;
    display: flex; flex-direction: column;
  }
  .explorer { flex: 1; min-height: 0; }
  .foot {
    display: flex; align-items: center; gap: 8px; flex-shrink: 0;
    padding: 5px 6px 5px 12px; border-top: 1px solid var(--border);
  }
  .version { font-size: 11.5px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; }
  .foot button { display: flex; align-items: center; gap: 5px; margin-left: auto; padding: 3px 8px; font-size: 12px; }
  main { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .tabbar { display: flex; overflow-x: auto; background: var(--panel); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .tabbar::-webkit-scrollbar { height: 0; }
  .tab {
    display: flex; align-items: center; gap: 6px; padding: 0 4px 0 10px; height: 34px; cursor: pointer;
    color: var(--muted); border-right: 1px solid var(--border); white-space: nowrap; outline: none;
    box-shadow: inset 0 2px 0 var(--c);
  }
  .tab:hover { color: var(--text); }
  .tab.active { color: var(--text); background: var(--bg); box-shadow: inset 0 2px 0 var(--c), inset 0 -2px 0 var(--accent); }
  .tname { max-width: 220px; overflow: hidden; text-overflow: ellipsis; }
  .tab.dragging { background: var(--hover); cursor: grabbing; }
  .tconn { max-width: 160px; overflow: hidden; text-overflow: ellipsis; }
  .tdb { font-size: 11px; color: var(--faint); }
  .close { padding: 3px; opacity: 0; }
  .tab:hover .close, .tab.active .close { opacity: 1; }
  .views { flex: 1; min-height: 0; position: relative; }
  .view { position: absolute; inset: 0; }
  .view.hidden { visibility: hidden; pointer-events: none; }
  .welcome { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; }
  .welcome .logo { color: var(--accent); }
  .welcome h1 { margin: 0; font-size: 22px; }
  .welcome p { margin: 0; }
  .keys { display: grid; gap: 4px; margin: 10px 0 14px; font-size: 12.5px; text-align: center; }
  .toast {
    position: fixed; right: 16px; bottom: 16px; z-index: 50; max-width: 520px; display: flex; gap: 8px; align-items: flex-start;
    padding: 10px 8px 10px 14px; background: var(--panel-2); border: 1px solid var(--border); border-left: 3px solid var(--green);
    border-radius: 6px; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45); white-space: pre-wrap; word-break: break-word;
    user-select: text; -webkit-user-select: text;
  }
  .toast.error { border-left-color: var(--red); }
  .toast button { padding: 2px; }
</style>
