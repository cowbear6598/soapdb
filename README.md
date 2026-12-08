# soapdb

A SQL Server client in the spirit of Rider / DataGrip's database tools.
Tauri 2 + Rust ([tiberius](https://crates.io/crates/tiberius)) + Svelte 5 + CodeMirror.

## Features

- **Connections**: host / `host\INSTANCE` / port, SQL login, encryption and certificate options, colour tag.
  Passwords go in the system keychain (or are asked once per run).
- **Database Explorer**: connection → databases → schemas → tables / views / procedures / functions →
  columns, keys & indexes, foreign keys. Loaded lazily; filter box; context menus.
- **SQL console** (one session per console, like Rider):
  - `⌘⏎` runs the statement at the caret (or the selection); `⇧⌘⏎` runs the whole script batch by batch at `GO` (`GO n` repeats).
  - Several result tabs, an Output log with timings / affected rows / errors (click an error to jump to its line).
  - Schema-aware completion, database switcher, open-transaction indicator with Commit / Rollback, Cancel.
- **Table editor**: paging, WHERE / ORDER BY boxes, sort by header, edit cells (type over or double-click),
  copy / paste cells (`⌘C` / `⌘V`; one copied value fills the selection), Set NULL, add / delete rows, preview the SQL, Submit (`⌘⏎`). All changes run in one transaction and every
  UPDATE / DELETE must hit exactly one row (primary key, or all comparable columns when there is none), otherwise nothing is saved.

- **Schema compare**: pick a source and a target database (on any two connections) and see what differs:
  tables with their columns, keys, indexes, constraints and defaults, views, functions, procedures and triggers,
  and the permissions granted or denied on each, as a side-by-side DDL diff. Tick what to bring over, preview the script that updates the target, then
  run it: it asks twice, names what loses data, and runs as one transaction, so a failure changes nothing.
  Both logins need VIEW DEFINITION. Not compared: users, roles and permissions on anything but an object (a grant to a user the target lacks is left out, and it says so), user-defined types, sequences, synonyms, columnstore / XML / spatial
  indexes, and table data. Not scripted (it says so): changes to IDENTITY, which need the table rebuilt.

## Updates and releases

The app asks GitHub every minute whether a newer release exists and offers to install it; the sidebar footer shows the
running version and a button that checks on demand (dev builds don't check).

Every push to `main` runs `.github/workflows/release.yml`, which builds macOS (Apple silicon and Intel), Windows and
Linux bundles and publishes them as release `v<version>`, taking the version from `src-tauri/Cargo.toml`. A version
that is already published is skipped, so **bump the version to ship an update**. Update bundles are signed with the
key in the `TAURI_SIGNING_PRIVATE_KEY` repository secret (its public half is `plugins.updater.pubkey` in
`tauri.conf.json`); installed apps reject updates signed with any other key.

## Develop

```sh
pnpm install
pnpm dev            # tauri dev (Vite on :5174)
pnpm build          # bundle
cargo test --workspace
pnpm --dir ui check
```

Live tests against a real server (skipped unless `SOAPDB_TEST_HOST` is set):

```sh
docker run -d --name soapdb-mssql --platform linux/amd64 -e ACCEPT_EULA=Y \
  -e 'MSSQL_SA_PASSWORD=Soapdb_Test#2026' -p 14330:1433 mcr.microsoft.com/mssql/server:2019-latest
SOAPDB_TEST_HOST=localhost SOAPDB_TEST_PORT=14330 SOAPDB_TEST_PASSWORD='Soapdb_Test#2026' cargo test --test live
```

Layout: `crates/soapdb-core` (driver, script splitting, metadata, edits; no Tauri), `src-tauri` (commands,
sessions, keychain), `ui` (Svelte).
