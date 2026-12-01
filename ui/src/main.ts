import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'

// The WebView's own menu offers Reload, which would drop unsaved edits.
// Text fields keep it for copy and paste.
document.addEventListener('contextmenu', (e) => {
  if (!(e.target as Element).closest('input, textarea, [contenteditable="true"]')) e.preventDefault()
})

mount(App, {
  target: document.getElementById('app')!,
})
