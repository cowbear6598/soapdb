// Open consoles and table editors. Kept in localStorage so they come back after a restart;
// each console's text is stored under `console:<id>`.
import { api, type CompletionSchema, type TableRef } from './api'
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

export type Tab = ConsoleTab | TableTab

export const tabs = $state({ list: [] as Tab[], active: null as string | null })

export function persist() {
  localStorage.setItem('tabs', JSON.stringify(tabs.list))
  localStorage.setItem('activeTab', tabs.active ?? '')
}

export function restore() {
  let list: Tab[] = []
  try {
    list = JSON.parse(localStorage.getItem('tabs') ?? '[]')
  } catch {
    // A corrupt entry just means starting with no tabs.
  }
  tabs.list = list
  for (const t of list) api.openSession(t.id, t.profileId, t.kind === 'console' ? t.database : t.table.database).catch(() => {})
  const active = localStorage.getItem('activeTab')
  tabs.active = list.some((t) => t.id === active) ? active : (list[0]?.id ?? null)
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
  persist()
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

export function closeTab(id: string) {
  const i = tabs.list.findIndex((t) => t.id === id)
  if (i === -1) return
  tabs.list.splice(i, 1)
  localStorage.removeItem(`console:${id}`)
  api.closeSession(id).catch(() => {})
  if (tabs.active === id) tabs.active = tabs.list[Math.min(i, tabs.list.length - 1)]?.id ?? null
  persist()
}

export function closeProfileTabs(profileId: string) {
  for (const t of tabs.list.filter((t) => t.profileId === profileId)) closeTab(t.id)
}

// Completion schemas, fetched once per connection and database.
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
