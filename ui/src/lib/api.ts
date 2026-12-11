// Keep in sync with src-tauri/src/commands.rs and crates/soapdb-core.
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type Encryption = 'on' | 'required' | 'off' | 'not_supported'

export interface Profile {
  id: string
  name: string
  host: string
  port: number | null
  user: string
  database: string | null
  encryption: Encryption
  trust_server_certificate: boolean
  save_password: boolean
  color: string | null
}

/** null is SQL NULL. */
export type Cell = string | null

export interface ResultColumn {
  name: string
  type_name: string
  numeric: boolean
}

export interface ResultSet {
  columns: ResultColumn[]
  rows: Cell[][]
  total: number
}

export interface Database {
  name: string
  available: boolean
}

export type ObjectKind = 'table' | 'view' | 'procedure' | 'function'

export interface DbObject {
  schema: string
  name: string
  kind: ObjectKind
}

export interface TableRef {
  database: string
  schema: string
  name: string
}

export interface ColumnInfo {
  name: string
  data_type: string
  base_type: string
  nullable: boolean
  identity: boolean
  computed: boolean
  primary_key: number | null
  default: string | null
  clr: boolean
  writable: boolean
}

export interface IndexInfo {
  name: string
  primary_key: boolean
  unique: boolean
  clustered: boolean
  columns: string[]
}

export interface ForeignKey {
  name: string
  columns: string[]
  ref_schema: string
  ref_table: string
  ref_columns: string[]
}

export interface SessionInfo {
  database: string
  transactions: number
}

export interface Message {
  kind: 'info' | 'error'
  text: string
  line: number | null
}

export interface Executed extends ResultSet {
  sql: string
}

export interface RunOutput {
  range: [number, number] | null
  results: Executed[]
  messages: Message[]
  failed: boolean
  info: SessionInfo | null
}

export type CompletionSchema = Record<string, Record<string, string[]>>

export interface PageRequest {
  table: TableRef
  filter: string
  order: string
  offset: number
  limit: number
}

export interface Page extends ResultSet {
  /** Table column details, in the same order as `columns`. */
  info: ColumnInfo[]
  sql: string
}

export type Change =
  | { kind: 'insert'; values: Record<string, Cell> }
  | { kind: 'update'; original: Record<string, Cell>; values: Record<string, Cell> }
  | { kind: 'delete'; original: Record<string, Cell> }

export interface Endpoint {
  profile_id: string
  database: string
}

export type DiffKind = 'schema' | 'table' | 'view' | 'function' | 'procedure' | 'trigger'

/** What applying the difference does to the target: create, alter or drop. */
export type DiffChange = 'add' | 'modify' | 'remove'

export interface Difference {
  id: string
  kind: DiffKind
  schema: string
  /** Empty for a schema. */
  name: string
  change: DiffChange
  /** DDL on each side; empty where the object doesn't exist. */
  source: string
  target: string
}

export interface Compared {
  differences: Difference[]
  identical: number
}

export interface SyncWarning {
  /** danger: data is lost. */
  level: 'danger' | 'warning'
  object: string
  text: string
}

export interface SyncScript {
  batches: string[]
  warnings: SyncWarning[]
}

export interface SyncFailure {
  /** Index into the batches; null when it was the BEGIN or the COMMIT. */
  batch: number | null
  message: string
  rolled_back: boolean
}

export type Link = 'connected' | 'lost'

/** `link` is null once the connection has no session left. */
export const onConnection = (fn: (profileId: string, link: Link | null) => void) =>
  listen<[string, Link | null]>('connection', (e) => fn(...e.payload))

const PASSWORD_REQUIRED = 'PASSWORD_REQUIRED:'

/** The id of the connection whose password the backend needs, when that is what `error` says. */
export function passwordNeededFor(error: unknown): string | null {
  const text = String(error)
  return text.startsWith(PASSWORD_REQUIRED) ? text.slice(PASSWORD_REQUIRED.length) : null
}

export const api = {
  listProfiles: () => invoke<Profile[]>('list_profiles'),
  saveProfile: (profile: Profile, password: string | null) => invoke<Profile>('save_profile', { profile, password }),
  deleteProfile: (id: string) => invoke<void>('delete_profile', { id }),
  /** The string replaces the profile's connection settings; password is null when it has none. */
  parseConnectionString: (text: string, profile: Profile) =>
    invoke<{ profile: Profile; password: string | null }>('parse_connection_string', { text, profile }),
  formatConnectionString: (profile: Profile, password: string | null) => invoke<string>('format_connection_string', { profile, password }),
  testConnection: (profile: Profile, password: string | null) => invoke<string>('test_connection', { profile, password }),
  connect: (profileId: string, password: string | null = null) => invoke<Database[]>('connect', { profileId, password }),
  disconnect: (profileId: string) => invoke<void>('disconnect', { profileId }),
  databases: (profileId: string) => invoke<Database[]>('databases', { profileId }),
  objects: (profileId: string, database: string) =>
    invoke<{ schemas: string[]; objects: DbObject[] }>('objects', { profileId, database }),
  columns: (profileId: string, table: TableRef) => invoke<ColumnInfo[]>('columns', { profileId, table }),
  indexes: (profileId: string, table: TableRef) => invoke<IndexInfo[]>('indexes', { profileId, table }),
  foreignKeys: (profileId: string, table: TableRef) => invoke<ForeignKey[]>('foreign_keys', { profileId, table }),
  definition: (profileId: string, object: TableRef) => invoke<string | null>('definition', { profileId, object }),
  completion: (profileId: string, database: string) => invoke<CompletionSchema>('completion', { profileId, database }),
  openSession: (sessionId: string, profileId: string, database: string | null) =>
    invoke<void>('open_session', { sessionId, profileId, database }),
  closeSession: (sessionId: string) => invoke<void>('close_session', { sessionId }),
  cancel: (sessionId: string) => invoke<void>('cancel', { sessionId }),
  setDatabase: (sessionId: string, database: string) => invoke<SessionInfo>('set_database', { sessionId, database }),
  run: (sessionId: string, text: string, from: number, to: number, all: boolean, maxRows: number) =>
    invoke<RunOutput>('run', { sessionId, text, from, to, all, maxRows }),
  tablePage: (sessionId: string, request: PageRequest, refresh: boolean) =>
    invoke<Page>('table_page', { sessionId, request, refresh }),
  tableCount: (sessionId: string, table: TableRef, filter: string) => invoke<number>('table_count', { sessionId, table, filter }),
  previewChanges: (sessionId: string, table: TableRef, changes: Change[]) =>
    invoke<string[]>('preview_changes', { sessionId, table, changes }),
  applyChanges: (sessionId: string, table: TableRef, changes: Change[]) =>
    invoke<number>('apply_changes', { sessionId, table, changes }),
  compare: (id: string, source: Endpoint, target: Endpoint) => invoke<Compared>('compare', { id, source, target }),
  compareScript: (id: string, selected: string[]) => invoke<SyncScript>('compare_script', { id, selected }),
  /** Runs the batches on the compared target in one transaction; null means committed. */
  compareApply: (id: string, batches: string[]) => invoke<SyncFailure | null>('compare_apply', { id, batches }),
}

export const quote = (name: string) => `[${name.replace(/]/g, ']]')}]`

export const qualified = (t: TableRef) => `${quote(t.schema)}.${quote(t.name)}`
