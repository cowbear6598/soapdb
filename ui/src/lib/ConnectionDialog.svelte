<script lang="ts" module>
  import type { Profile } from './api'

  export const COLORS = [null, '#f07178', '#f0a35e', '#e5c07b', '#73c991', '#7aa2f7', '#c792ea']

  export const newProfile = (): Profile => ({
    id: '',
    name: '',
    host: 'localhost',
    port: null,
    user: 'sa',
    database: null,
    encryption: 'on',
    trust_server_certificate: false,
    save_password: true,
    color: null,
  })
</script>

<script lang="ts">
  import { api } from './api'
  import Modal from './Modal.svelte'

  let { profile, onclose, onsaved }: { profile: Profile; onclose: () => void; onsaved: (p: Profile) => void } = $props()

  // svelte-ignore state_referenced_locally
  let p = $state<Profile>({ ...profile })
  let password = $state('')
  let passwordTouched = $state(false)
  let portText = $state(p.port ? String(p.port) : '')
  let testing = $state(false)
  let test = $state<{ ok: boolean; text: string } | null>(null)
  let saving = $state(false)
  // svelte-ignore state_referenced_locally
  const isNew = !profile.id

  /** Two views of the same settings; switching converts one into the other. */
  let mode = $state<'fields' | 'string'>('fields')
  let connStr = $state('')
  /** False while a new connection only shows its suggested host and user, which aren't worth turning into a string. */
  let fieldsSet = $state(!isNew)

  function build(): Profile {
    const port = Number(portText)
    return {
      ...p,
      name: p.name.trim() || p.host.trim(),
      host: p.host.trim(),
      user: p.user.trim(),
      port: portText.trim() && port > 0 && port < 65536 ? Math.round(port) : null,
      database: p.database?.trim() || null,
    }
  }

  const pw = () => (passwordTouched ? password : null)

  /** In string mode the string is what counts: copies it into the fields. False, with the reason shown, if it can't be read. */
  async function readConnStr(): Promise<boolean> {
    if (mode === 'fields' || !connStr.trim()) return true
    try {
      const r = await api.parseConnectionString(connStr, $state.snapshot(p))
      Object.assign(p, r.profile)
      portText = p.port ? String(p.port) : ''
      if (r.password !== null) {
        password = r.password
        passwordTouched = true
      }
      fieldsSet = true
      return true
    } catch (e) {
      test = { ok: false, text: String(e) }
      return false
    }
  }

  async function setMode(next: 'fields' | 'string') {
    if (next === mode) return
    test = null
    if (next === 'string') connStr = fieldsSet ? await api.formatConnectionString(build(), pw()) : ''
    else if (!(await readConnStr())) return
    mode = next
  }

  const canSave = $derived(mode === 'string' ? !!connStr.trim() : !!p.host.trim() && !!p.user.trim())

  async function runTest() {
    testing = true
    test = null
    try {
      if (await readConnStr()) test = { ok: true, text: await api.testConnection(build(), pw()) }
    } catch (e) {
      test = { ok: false, text: String(e) }
    } finally {
      testing = false
    }
  }

  async function save() {
    saving = true
    test = null
    try {
      if (await readConnStr()) onsaved(await api.saveProfile(build(), pw()))
    } catch (e) {
      test = { ok: false, text: String(e) }
    } finally {
      saving = false
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== 'Enter' || !canSave) return
    const t = e.target
    const submit = t instanceof HTMLTextAreaElement ? e.metaKey || e.ctrlKey : t instanceof HTMLInputElement && t.type !== 'checkbox'
    if (submit) save()
  }
</script>

<Modal {onclose}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="dialog" onkeydown={keydown}>
    <div class="head">
      <div class="title">{isNew ? 'New SQL Server connection' : `Edit ${profile.name}`}</div>
      <div class="seg" role="tablist">
        <button role="tab" aria-selected={mode === 'fields'} class:on={mode === 'fields'} onclick={() => setMode('fields')}>Fields</button>
        <button role="tab" aria-selected={mode === 'string'} class:on={mode === 'string'} onclick={() => setMode('string')}>Connection string</button>
      </div>
    </div>
    <div class="form">
      <label class="wide">Name <input bind:value={p.name} placeholder={mode === 'fields' ? p.host || 'my server' : 'server name'} spellcheck="false" /></label>
      {#if mode === 'string'}
        <label class="wide">
          Connection string
          <textarea
            class="mono"
            bind:value={connStr}
            rows="5"
            placeholder={'Server=host,1433;Database=db;User Id=sa;Password=…;TrustServerCertificate=True\nor jdbc:sqlserver://host:1433;databaseName=db;user=sa;password=…'}
            spellcheck="false"
            autocomplete="off"
          ></textarea>
        </label>
      {:else}
        <div class="fields" oninput={() => (fieldsSet = true)}>
        <label class="host">Host <input bind:value={p.host} placeholder="localhost or host\INSTANCE" spellcheck="false" /></label>
        <label class="port">Port <input bind:value={portText} placeholder="1433" inputmode="numeric" /></label>
        <label>User <input bind:value={p.user} spellcheck="false" autocomplete="off" /></label>
        <label>
          Password
          <input
            type="password"
            bind:value={password}
            oninput={() => (passwordTouched = true)}
            placeholder={isNew ? '' : p.save_password ? 'unchanged' : 'asked when connecting'}
            autocomplete="off"
          />
        </label>
        <label class="wide">
          Database <input value={p.database ?? ''} oninput={(e) => (p.database = e.currentTarget.value)} placeholder="login's default" spellcheck="false" />
        </label>
        <label>
          Encryption
          <select bind:value={p.encryption}>
            <option value="on">Encrypt if available</option>
            <option value="required">Required</option>
            <option value="off">Login only</option>
            <option value="not_supported">None</option>
          </select>
        </label>
        <label class="check cert">
          <input type="checkbox" bind:checked={p.trust_server_certificate} /> Trust server certificate
        </label>
        </div>
      {/if}
      <label class="check wide">
        <input type="checkbox" bind:checked={p.save_password} /> Save password in the system keychain
      </label>
      {#if !isNew}
        <div class="wide colors">
          <span class="muted">Color</span>
          {#each COLORS as c (c)}
            <button
              class="swatch"
              class:on={p.color === c}
              style:--c={c ?? 'transparent'}
              title={c ? c : 'none'}
              aria-label={c ? `color ${c}` : 'no color'}
              onclick={() => (p.color = c)}
            ></button>
          {/each}
        </div>
      {/if}
    </div>
    {#if test}
      <div class="test mono" class:ok={test.ok}>{test.text}</div>
    {/if}
    <div class="actions">
      <button class="ghost" onclick={runTest} disabled={testing || !canSave}>{testing ? 'Testing…' : 'Test connection'}</button>
      <span class="grow"></span>
      <button class="ghost" onclick={onclose}>Cancel</button>
      <button class="primary" onclick={save} disabled={saving || !canSave}>Save</button>
    </div>
  </div>
</Modal>

<style>
  .dialog { width: 520px; padding: 18px; display: flex; flex-direction: column; gap: 14px; }
  .title { font-weight: 600; font-size: 14px; }
  .form { display: grid; grid-template-columns: 1fr 1fr; gap: 10px 12px; }
  .wide { grid-column: 1 / -1; }
  .form :global(.host) { grid-column: 1; }
  .port input { width: 100%; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .seg { display: flex; padding: 2px; gap: 2px; border-radius: 6px; background: var(--panel-2); border: 1px solid var(--border); }
  .seg button { border: none; background: none; padding: 2px 10px; font-size: 12px; color: var(--muted); border-radius: 4px; }
  .seg button:hover:not(:disabled) { background: none; color: var(--text); }
  .seg button.on { background: var(--hover); color: var(--text); }
  .fields { display: contents; }
  textarea { resize: vertical; min-height: 96px; font-size: 12px; line-height: 1.5; word-break: break-all; }
  .cert { align-self: end; padding-bottom: 6px; }
  .colors { display: flex; align-items: center; gap: 8px; font-size: 12px; }
  .swatch { width: 18px; height: 18px; padding: 0; border-radius: 50%; background: var(--c); border: 1px solid var(--border); }
  .swatch:hover:not(:disabled) { background: var(--c); transform: scale(1.1); }
  .swatch.on { box-shadow: 0 0 0 2px var(--bg), 0 0 0 3px var(--text); }
  .test { font-size: 12px; padding: 8px 10px; border-radius: 5px; white-space: pre-wrap; word-break: break-word; color: var(--red); background: color-mix(in srgb, var(--red) 10%, transparent); user-select: text; -webkit-user-select: text; }
  .test.ok { color: var(--green); background: color-mix(in srgb, var(--green) 10%, transparent); }
  .actions { display: flex; gap: 8px; align-items: center; }
  .grow { flex: 1; }
</style>
