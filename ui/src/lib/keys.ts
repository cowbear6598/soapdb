const isMac = /Mac|iPhone|iPad/.test(navigator.platform)

/** The shortcuts that have a hint on screen. Handlers and hints both read them here, so they can't drift apart. */
export const KEYS = {
  run: 'mod+enter',
  runAll: 'shift+mod+enter',
  submit: 'mod+enter',
  newConsole: 'shift+mod+l',
  deleteRows: 'mod+backspace',
}

const LABELS: Record<string, string> = isMac
  ? { mod: '⌘', shift: '⇧', alt: '⌥', enter: '⏎', backspace: '⌫' }
  : { mod: 'Ctrl', shift: 'Shift', alt: 'Alt', enter: 'Enter', backspace: 'Backspace' }
/** Each platform's own modifier order, so a combo can be written in any order. */
const ORDER = isMac ? ['alt', 'shift', 'mod'] : ['mod', 'alt', 'shift']
const rank = (key: string) => (ORDER.includes(key) ? ORDER.indexOf(key) : ORDER.length)

/** `hotkey('shift+mod+enter')` reads ⇧⌘⏎ on macOS and Ctrl+Shift+Enter elsewhere. */
export function hotkey(combo: string) {
  return combo
    .split('+')
    .sort((a, b) => rank(a) - rank(b))
    .map((key) => LABELS[key] ?? key.toUpperCase())
    .join(isMac ? '' : '+')
}

/** Either of ⌘ and Ctrl counts as mod on every platform, and modifiers the combo doesn't name are ignored. */
export function pressed(e: KeyboardEvent, combo: string) {
  return combo.split('+').every((key) => {
    if (key === 'mod') return e.metaKey || e.ctrlKey
    if (key === 'shift') return e.shiftKey
    if (key === 'alt') return e.altKey
    return e.key.toLowerCase() === key
  })
}

/** CodeMirror spells `shift+mod+enter` as `Shift-Mod-Enter`. */
export const codeMirrorKey = (combo: string) =>
  combo
    .split('+')
    .map((key) => (key.length === 1 ? key : key[0].toUpperCase() + key.slice(1)))
    .join('-')
