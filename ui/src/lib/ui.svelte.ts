import { api, passwordNeededFor, type Endpoint, type Profile } from './api'

export const ui = $state({
  toast: null as { text: string; error: boolean } | null,
  prompt: null as null | {
    title: string
    detail?: string
    placeholder?: string
    password?: boolean
    resolve: (v: string | null) => void
  },
  profiles: [] as Profile[],
})

let toastTimer: ReturnType<typeof setTimeout> | undefined

export function notify(text: string, error = false) {
  ui.toast = { text, error }
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (ui.toast = null), error ? 7000 : 3500)
}

export function ask(title: string, opts: { detail?: string; placeholder?: string; password?: boolean } = {}) {
  return new Promise<string | null>((resolve) => (ui.prompt = { title, ...opts, resolve }))
}

export const profileById = (id: string) => ui.profiles.find((p) => p.id === id)

export const server = (p: Profile) => `${p.host}${p.port ? `,${p.port}` : ''}`

export const endpointLabel = (e: Endpoint) => `${profileById(e.profile_id)?.name ?? 'missing connection'} · ${e.database}`

/**
 * Runs `fn`; whenever the backend needs a connection's password, asks for it, connects, and
 * runs it again. Returns undefined when the user cancels or three passwords were wrong.
 */
export async function withPassword<T>(fn: () => Promise<T>): Promise<T | undefined> {
  let wrong = 0
  for (;;) {
    let profileId: string
    try {
      return await fn()
    } catch (e) {
      const needed = passwordNeededFor(e)
      if (needed === null) throw e
      profileId = needed
    }
    const p = profileById(profileId)
    for (;;) {
      if (wrong === 3) return undefined
      const pw = await ask(`Password for ${p?.name ?? 'connection'}`, { detail: p ? `${p.user} @ ${server(p)}` : undefined, password: true })
      if (pw === null) return undefined
      try {
        await api.connect(profileId, pw)
        break
      } catch (e) {
        notify(String(e), true)
        wrong++
      }
    }
  }
}

export async function attempt<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch (e) {
    notify(String(e), true)
    return undefined
  }
}

export const uid = () => crypto.randomUUID()
