import { api, PASSWORD_REQUIRED, type Profile } from './api'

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

/**
 * Runs `fn`; if the backend needs the connection's password, asks for it,
 * connects, and tries once more. Returns undefined when the user cancels.
 */
export async function withPassword<T>(profileId: string, fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch (e) {
    if (String(e) !== PASSWORD_REQUIRED) throw e
  }
  const p = profileById(profileId)
  for (let attempt = 0; attempt < 3; attempt++) {
    const pw = await ask(`Password for ${p?.name ?? 'connection'}`, {
      detail: p ? `${p.user} @ ${p.host}${p.port ? `,${p.port}` : ''}` : undefined,
      password: true,
    })
    if (pw === null) return undefined
    try {
      await api.connect(profileId, pw)
      return await fn()
    } catch (e) {
      notify(String(e), true)
    }
  }
  return undefined
}

/** Runs `fn`, showing any error as a toast. */
export async function attempt<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch (e) {
    notify(String(e), true)
    return undefined
  }
}

export const uid = () => crypto.randomUUID()
