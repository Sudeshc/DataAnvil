# DataForge

A blazing-fast, native **Universal Database GUI Studio** built in **Rust** (`egui` / `eframe`) for Windows 11 — designed as a lightweight, visually enhanced alternative to DBeaver with zero JVM overhead.

## Supported Database Engines (18 Native Rust Drivers)

- **Relational SQL**: **PostgreSQL**, **MySQL**, **MariaDB**, **SQL Server (MSSQL)**, **Azure SQL**, **CockroachDB**, and **TiDB** — native Rust drivers with Windows Schannel TLS/SSL
- **NoSQL, Document & Search (with SQL-to-NoSQL Querying & Interactive Document Tree)**:
  - **MongoDB** & **AWS DocumentDB** — native `OP_MSG` / BSON / SCRAM-SHA-256 / TLS driver with **SQL `SELECT` translation**, native `db.col.find()` / `aggregate()` / `countDocuments()`, schema sampling, real `listIndexes`, and `EXPLAIN`
  - **Elasticsearch / OpenSearch** — native REST + **SQL-to-DSL** & native JSON `_search`
  - **Apache CouchDB** — native HTTP/Mango + **SQL-to-Mango `_find`**
  - **Apache Cassandra / ScyllaDB** — native CQL Binary Protocol v4 driver
  - **Amazon DynamoDB** — native AWS SigV4 JSON + **SQL / PartiQL** querying + GSI introspection
  - **Redis / Valkey** — native RESP2 TCP/TLS keyspace browser + CLI command execution
- **Analytical & Cloud Warehouses**: **ClickHouse** (native HTTP/HTTPS `JSONCompact` driver), **Amazon Redshift**, and **TimescaleDB**
- **Embedded**: **SQLite** (bundled zero-setup `rusqlite` + automatic first-run **Sample E-Commerce Analytics Database**)

## Key Features & Visual Enhancements

- **Always-Visible Multi-Connection Database Navigator (DataGrip / DBeaver Style)**
  - Run **2–4+ simultaneous live connections** across SQLite, PostgreSQL, MySQL, and SQL Server in one workspace
  - Clean bordered per-connection cards with flat indented object trees (`Tables`, `Views`, `Indexes`, `Triggers`, `Relationships`), active-table accent highlight, double-click to browse data, and right-click context menus (`View Data`, `Columns`, `Indexes`, `DDL`)
  - **`Ctrl+K` Global Quick Jump Palette** fuzzy-searching tables, views, columns, and indexes across all active connections
- **Dedicated Table Browser & Visual Filter Builder (TablePlus / Beekeeper Style)**
  - Visual multi-rule filter bar (`[✓] [Column ▾] [Operator ▾] [Value] [+] [-] [Apply] [Reset]`) with 1-click `<>` toggle to raw SQL `WHERE` clauses
  - Bottom Table Mode Pill Bar: **Data**, **Structure** (Columns + PK/FK badges), **Indexes** (type, unique, columns, definition), **FKs**, **DDL**, **Charts**, **Profiler**, and **JSON**
  - **Color-Coded Staging Grid & Clickable `→` FK Jump**: green staged inserts, amber edited cells, red staged deletes, gold active-cell focus border, and clickable `→` FK buttons that jump straight to the referenced parent row
  - **Vertical Row Details Inspector**: inspect all columns of the selected row stacked with types, auto-formatted JSON, and 1-click Copy Value / Copy Row JSON
- **Environment Safety Chrome & Connection Manager Wizard**
  - TablePlus-style color-coded centered active connection pill (**LOCAL** green, **DEV** blue, **STAGING** amber, **PROD** red) + Beekeeper-style full-red Production bottom status bar with DataGrip breadcrumb (`Engine > Connection > DB > Tab`)
  - Visual circular engine badges (`Pg`, `My`, `Ms`, `Sl`), tabbed **General** / **SSL & Safety** / **SSH Tunnel** / **Paste URI** wizard, **1-Click Docker Dev Stack** preset, and **Read-Only Guard**
- **Interactive Visual ER Diagram**
  - Crisp solid-header table/view cards, zoom & pan, bright Bezier foreign-key connectors with `N : 1` pills, floating bottom control dock, auto-layout, relationship highlighting, and 1-click **Query Table**
- **Instant Auto-Charts & Column Data Profiler**
  - Switch any SQL result directly into **Vertical Bar**, **Horizontal Bar**, **Line / Trend**, or **Donut Share** charts with automatic X/Y metric detection
  - Built-in **Column Data Profiler** showing completeness %, null count, distinct values, min/avg/max numeric stats, and top value frequencies
- **Multi-Tab SQL Workbench & Export Power Tools**
  - SQL Editor with **line-number gutter**, custom SQL syntax highlighting, context-aware schema autocomplete, SQL Formatter (`Ctrl+Shift+F`), Query Execution Plan (`EXPLAIN`), Query History, and Saved Snippets
  - Export any result set to **CSV**, **JSON**, **SQL `INSERT`s**, and **Markdown**

## Local Docker Test Databases

Spin up real seeded **PostgreSQL 16** (`:5439`), **MySQL 8.4** (`:3309`), and **SQL Server 2022** (`:1439`) containers to test all 4 engines end-to-end:

```powershell
cd DataForge\docker
docker compose up -d --wait

# Run live Rust driver integration tests against all 3 Docker databases
cd ..
cargo test live_docker_all_three_engines -- --ignored --nocapture
```

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Enter` or `F5` | Run active SQL query |
| `Ctrl+K` | Open Global Quick Jump Palette |
| `Ctrl+Shift+F` | Format SQL |
| `Ctrl+Space` | Toggle schema autocomplete |
| `Ctrl+T` | Open new SQL tab |

## Building & Running

```powershell
cd DataForge

# Run tests
cargo test

# Run in dev mode
cargo run

# Build optimized standalone Windows 11 executable
cargo build --release
```

The standalone executable is generated at `target\release\data_forge.exe`.

## License & Copyright

Copyright (c) 2026 Sudesh.

Licensed under the [MIT License](LICENSE).
