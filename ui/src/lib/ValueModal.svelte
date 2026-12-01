<script lang="ts">
  import Modal from './Modal.svelte'
  import type { Cell } from './api'

  interface Props {
    title: string
    detail: string
    value: Cell | undefined
    editable: boolean
    onclose: () => void
    onsave?: (v: Cell) => void
  }
  let { title, detail, value, editable, onclose, onsave }: Props = $props()

  // svelte-ignore state_referenced_locally
  let text = $state(value ?? '')
  // svelte-ignore state_referenced_locally
  let isNull = $state(value === null)

  // JSON is easier to read pretty-printed; offered when the value parses.
  const json = $derived.by(() => {
    try {
      const v = JSON.parse(text)
      return typeof v === 'object' && v !== null
    } catch {
      return false
    }
  })

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && editable) save()
  }

  function save() {
    onsave?.(isNull ? null : text)
    onclose()
  }
</script>

<Modal {onclose}>
  <div class="dialog" role="dialog" tabindex="-1" onkeydown={keydown}>
    <div class="head">
      <span class="title">{title}</span>
      <span class="muted mono">{detail}</span>
    </div>
    <!-- svelte-ignore a11y_autofocus -->
    <textarea
      class="mono"
      bind:value={text}
      readonly={!editable}
      spellcheck="false"
      autofocus
      placeholder={isNull ? 'NULL' : ''}
      oninput={() => (isNull = false)}
    ></textarea>
    <div class="actions">
      <span class="muted">{isNull ? 'NULL' : `${text.length} characters`}</span>
      <span class="grow"></span>
      {#if json}<button class="ghost" onclick={() => (text = JSON.stringify(JSON.parse(text), null, 2))}>Format JSON</button>{/if}
      <button class="ghost" onclick={() => navigator.clipboard.writeText(text)}>Copy</button>
      {#if editable}
        <button class="ghost" onclick={() => ((isNull = true), (text = ''))}>Set NULL</button>
        <button class="ghost" onclick={onclose}>Cancel</button>
        <button class="primary" onclick={save}>Apply <kbd>⌘⏎</kbd></button>
      {:else}
        <button class="primary" onclick={onclose}>Close</button>
      {/if}
    </div>
  </div>
</Modal>

<style>
  .dialog { width: min(760px, 90vw); height: min(560px, 80vh); padding: 14px; display: flex; flex-direction: column; gap: 10px; outline: none; }
  .head { display: flex; gap: 10px; align-items: baseline; }
  .title { font-weight: 600; }
  textarea {
    flex: 1; resize: none; background: var(--bg); color: var(--text); border: 1px solid var(--border); border-radius: 5px;
    padding: 8px; font-size: 12.5px; outline: none; user-select: text; -webkit-user-select: text;
  }
  textarea:focus { border-color: var(--blue); }
  .actions { display: flex; align-items: center; gap: 8px; }
  .grow { flex: 1; }
  .primary kbd { color: #1a1205; opacity: 0.6; }
</style>
