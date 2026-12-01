import type { Attachment } from 'svelte/attachments'

/** Close a floating menu on a pointer press or wheel outside `el`, Escape, or the window losing focus or resizing. */
export function dismiss(onclose: () => void): Attachment<HTMLElement> {
  return (el) => {
    const away = (e: Event) => !el.contains(e.target as Node) && onclose()
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onclose()
    const listeners: [string, EventListener, boolean?][] = [
      ['pointerdown', away, true],
      ['wheel', away, true],
      ['keydown', key as EventListener],
      ['blur', onclose],
      ['resize', onclose],
    ]
    for (const [type, fn, capture] of listeners) addEventListener(type, fn, capture)
    return () => {
      for (const [type, fn, capture] of listeners) removeEventListener(type, fn, capture)
    }
  }
}
