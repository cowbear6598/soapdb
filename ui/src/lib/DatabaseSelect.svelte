<script lang="ts">
  import { api, type Database } from './api'
  import { attempt, withPassword } from './ui.svelte'

  interface Props {
    profileId: string
    value: string | null
    /** Shown while no database is chosen. */
    placeholder: string
    title?: string
    onchange: (database: string) => void
  }
  let { profileId, value, placeholder, title = 'Database', onchange }: Props = $props()

  // Listed when the select is first reached for, so a tab doesn't connect just by being shown.
  let loaded = $state.raw<{ profileId: string; list: Database[] } | null>(null)
  const list = $derived(loaded?.profileId === profileId ? loaded.list : [])

  async function load() {
    const id = profileId
    if (loaded?.profileId === id) return
    const found = await attempt(() => withPassword(() => api.databases(id)))
    if (found) loaded = { profileId: id, list: found }
  }
</script>

<select value={value ?? ''} {title} onpointerdown={load} onfocus={load} onchange={(e) => onchange(e.currentTarget.value)}>
  {#if value && !list.some((d) => d.name === value)}<option {value}>{value}</option>{/if}
  {#if !value}<option value="">{placeholder}</option>{/if}
  {#each list as d (d.name)}
    <option value={d.name} disabled={!d.available}>{d.name}</option>
  {/each}
</select>
