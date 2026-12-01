<script lang="ts">
  import Modal from './Modal.svelte'

  let {
    title,
    detail = '',
    placeholder = '',
    password = false,
    onresult,
  }: { title: string; detail?: string; placeholder?: string; password?: boolean; onresult: (value: string | null) => void } = $props()

  let value = $state('')
  let input: HTMLInputElement

  $effect(() => input.focus())

  // A password may legitimately be empty or have spaces, so it's sent untrimmed.
  const result = () => (password ? value : value.trim())
  const ok = () => password || !!value.trim()

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && ok()) onresult(result())
  }
</script>

<Modal top onclose={() => onresult(null)}>
  <div class="dialog">
    <div class="title">{title}</div>
    {#if detail}<div class="muted detail">{detail}</div>{/if}
    <input bind:this={input} bind:value {placeholder} type={password ? 'password' : 'text'} spellcheck="false" onkeydown={keydown} />
    <div class="actions">
      <button class="ghost" onclick={() => onresult(null)}>Cancel</button>
      <button class="primary" disabled={!ok()} onclick={() => onresult(result())}>OK</button>
    </div>
  </div>
</Modal>

<style>
  .dialog { width: 400px; padding: 16px; display: flex; flex-direction: column; gap: 12px; }
  .title { font-weight: 600; }
  .detail { font-size: 12px; margin-top: -6px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
