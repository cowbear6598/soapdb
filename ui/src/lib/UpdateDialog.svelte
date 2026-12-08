<script lang="ts">
  import type { Update } from '@tauri-apps/plugin-updater'
  import Modal from './Modal.svelte'
  import { install, later, updater } from './updater.svelte'

  let { update }: { update: Update } = $props()

  const busy = $derived(!!updater.progress)
  const percent = $derived(updater.progress?.total ? Math.min(100, Math.round((updater.progress.done / updater.progress.total) * 100)) : null)
</script>

<Modal onclose={later}>
  <div class="dialog" role="dialog" aria-label="Update available">
    <div class="title">soapdb {update.version} is available</div>
    <div class="muted">You have {update.currentVersion}. Updating restarts soapdb: table edits you haven't submitted and open transactions are lost.</div>
    {#if update.body?.trim()}<pre class="notes">{update.body.trim()}</pre>{/if}
    {#if busy}
      <div class="bar" class:busy={percent === null}><div style:width="{percent ?? 100}%"></div></div>
      <div class="muted small">{percent === null ? 'Downloading…' : percent < 100 ? `Downloading… ${percent}%` : 'Installing…'}</div>
    {/if}
    {#if updater.error}<div class="error">{updater.error}</div>{/if}
    <div class="actions">
      <button class="ghost" onclick={later} disabled={busy}>Later</button>
      <button class="primary" onclick={install} disabled={busy}>Update and restart</button>
    </div>
  </div>
</Modal>

<style>
  .dialog { width: 440px; padding: 16px; display: flex; flex-direction: column; gap: 12px; }
  .title { font-weight: 600; font-size: 14px; }
  .small { font-size: 12px; margin-top: -6px; }
  .notes {
    margin: 0; max-height: 200px; overflow: auto; padding: 8px 10px; background: var(--bg); border: 1px solid var(--border);
    border-radius: 5px; font: inherit; font-size: 12.5px; white-space: pre-wrap; word-break: break-word;
    user-select: text; -webkit-user-select: text;
  }
  .bar { height: 4px; background: var(--panel-2); border-radius: 2px; overflow: hidden; }
  .bar div { height: 100%; background: var(--accent); transition: width 0.15s; }
  .bar.busy div { animation: pulse 1.2s ease-in-out infinite; }
  .error { color: var(--red); white-space: pre-wrap; word-break: break-word; user-select: text; -webkit-user-select: text; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
