import { basicSetup } from 'codemirror'
import { EditorView } from '@codemirror/view'
import { oneDark } from '@codemirror/theme-one-dark'

/** What the SQL editor and the diff view look alike in. */
export const sqlLook = [
  basicSetup,
  oneDark,
  EditorView.theme(
    {
      '&': { backgroundColor: 'var(--bg)' },
      '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '1.6' },
      '.cm-gutters': { backgroundColor: 'var(--bg)', border: 'none', color: 'var(--faint)' },
      '&.cm-focused': { outline: 'none' },
    },
    { dark: true },
  ),
]
