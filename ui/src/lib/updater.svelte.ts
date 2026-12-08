import { getVersion } from '@tauri-apps/api/app'
import { relaunch } from '@tauri-apps/plugin-process'
import { check, type Update } from '@tauri-apps/plugin-updater'
import { notify } from './ui.svelte'

const INTERVAL = 60_000

export const version = getVersion()

export const updater = $state({
  available: null as Update | null,
  /** Whether the dialog offering `available` is showing. */
  open: false,
  checking: false,
  /** Bytes downloaded so far, while installing. */
  progress: null as { done: number; total: number | null } | null,
  error: '',
})

/** The version the user answered Later to: the timer doesn't ask about it again, the sidebar button still does. */
let declined = ''

const dispose = (update: Update | null) => void update?.close().catch(() => {})

/** `manual` checks report "up to date" and errors; the timer's stay quiet (offline, no release yet). */
export async function checkForUpdate(manual = false) {
  if (updater.checking || updater.progress) return
  // A dev build has no bundle to replace, and the timer doesn't run in one.
  if (import.meta.env.DEV) return notify('Updates are off in dev builds.')
  updater.checking = true
  try {
    const found = await check()
    if (!found) {
      if (manual) notify(`soapdb ${await version} is the latest version.`)
      return
    }
    if (updater.available?.version === found.version) dispose(found)
    else {
      dispose(updater.available)
      updater.available = found
    }
    if (manual || found.version !== declined) updater.open = true
  } catch (e) {
    if (manual) notify(`Could not check for updates: ${e}`, true)
  } finally {
    updater.checking = false
  }
}

export function later() {
  if (updater.progress) return
  declined = updater.available?.version ?? ''
  updater.open = false
  updater.error = ''
}

export async function install() {
  const update = updater.available
  if (!update || updater.progress) return
  updater.error = ''
  updater.progress = { done: 0, total: null }
  try {
    await update.downloadAndInstall((e) => {
      if (e.event === 'Started') updater.progress = { done: 0, total: e.data.contentLength ?? null }
      else if (e.event === 'Progress' && updater.progress) updater.progress.done += e.data.chunkLength
    })
    await relaunch()
  } catch (e) {
    updater.error = String(e)
    updater.progress = null
  }
}

export function startUpdater() {
  if (import.meta.env.DEV) return
  checkForUpdate()
  const timer = setInterval(() => checkForUpdate(), INTERVAL)
  return () => clearInterval(timer)
}
