// Tabs are kept in localStorage so they come back after a restart;
// each console's text is stored under `console:<id>`.
import { api, type CompletionSchema, type Endpoint, type TableRef } from './api'
import { uid } from './ui.svelte'

export interface ConsoleTab {
  id: string
  kind: 'console'
  profileId: string
  database: string | null
  title: string
}

export interface TableTab {
  id: string
  kind: 'table'
  profileId: string
  table: TableRef
  title: string
}

/** A side's `database` is empty until one is chosen. */
export interface CompareTab {
  id: string
  kind: 'compare'
  source: Endpoint
  target: Endpoint
}

export type Tab = ConsoleTab | TableTab | CompareTab

export const tabs = $state({ list: [] as Tab[], active: null as string | null })

/** The connections a tab uses; the first one gives it its colour. */
export const profilesOf = (t: Tab) => (t.kind === 'compare' ? [t.source.profile_id, t.target.profile_id] : [t.profileId])

export const titleOf = (t: Tab) => (t.kind === 'compare' ? `${t.source.database || '?'} → ${t.target.database || '?'}` : t.title)

export function restore() {
  let list: Tab[] = []
  try {
    list = JSON.parse(localStorage.getItem('tabs') ?? '[]')
    list = list.filter((t) => t.kind !== 'compare' || t.target)
  } catch {
    // A corrupt entry just means starting with no tabs.
  }
  tabs.list = list
  for (const t of list) {
    // A compare tab's session is opened by each compare, on the target of the moment.
    if (t.kind !== 'compare') api.openSession(t.id, t.profileId, t.kind === 'console' ? t.database : t.table.database).catch(() => {})
  }
  const active = localStorage.getItem('activeTab')
  tabs.active = list.some((t) => t.id === active) ? active : (list[0]?.id ?? null)
  // From here on, whatever changes in a tab is saved.
  $effect.root(() => {
    $effect(() => {
      localStorage.setItem('tabs', JSON.stringify(tabs.list))
      localStorage.setItem('activeTab', tabs.active ?? '')
    })
  })
}

export const consoleText = (id: string) => localStorage.getItem(`console:${id}`) ?? ''
export const saveConsoleText = (id: string, text: string) => localStorage.setItem(`console:${id}`, text)

/** Text to put into a console when it first mounts (e.g. a routine's definition). */
const pending = new Map<string, string>()
export const takePending = (id: string) => {
  const t = pending.get(id)
  pending.delete(id)
  return t
}

export function activate(id: string) {
  tabs.active = id
}

export async function openConsole(profileId: string, database: string | null, text?: string) {
  const n = tabs.list.filter((t) => t.kind === 'console').length + 1
  const tab: ConsoleTab = { id: uid(), kind: 'console', profileId, database, title: `console ${n}` }
  await api.openSession(tab.id, profileId, database)
  if (text !== undefined) {
    saveConsoleText(tab.id, text)
    pending.set(tab.id, text)
  }
  tabs.list.push(tab)
  activate(tab.id)
}

export async function openTable(profileId: string, table: TableRef) {
  const same = (a: TableRef) => a.database === table.database && a.schema === table.schema && a.name === table.name
  const existing = tabs.list.find((t) => t.kind === 'table' && t.profileId === profileId && same(t.table))
  if (existing) return activate(existing.id)
  const tab: TableTab = { id: uid(), kind: 'table', profileId, table, title: table.name }
  await api.openSession(tab.id, profileId, table.database)
  tabs.list.push(tab)
  activate(tab.id)
}

/** Opens a compare with `target` as the database to update; the source is chosen in the tab. */
export function openCompare(target: Endpoint) {
  const tab: CompareTab = { id: uid(), kind: 'compare', source: { profile_id: target.profile_id, database: '' }, target }
  tabs.list.push(tab)
  activate(tab.id)
}

export function closeTab(id: string) {
  const i = tabs.list.findIndex((t) => t.id === id)
  if (i === -1) return
  tabs.list.splice(i, 1)
  localStorage.removeItem(`console:${id}`)
  api.closeSession(id).catch(() => {})
  if (tabs.active === id) tabs.active = tabs.list[Math.min(i, tabs.list.length - 1)]?.id ?? null
}

export function closeProfileTabs(profileId: string) {
  for (const t of tabs.list.filter((t) => profilesOf(t).includes(profileId))) closeTab(t.id)
}

const completions = new Map<string, Promise<CompletionSchema>>()

export function completionFor(profileId: string, database: string): Promise<CompletionSchema> {
  const key = `${profileId}\n${database}`
  let p = completions.get(key)
  if (!p) {
    p = api.completion(profileId, database).catch(() => {
      completions.delete(key)
      return {}
    })
    completions.set(key, p)
  }
  return p
}

export function forgetCompletions(profileId: string) {
  for (const k of [...completions.keys()]) if (k.startsWith(`${profileId}\n`)) completions.delete(k)
}
