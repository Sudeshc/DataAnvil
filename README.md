# DataAnvil

A blazing-fast, native **Universal Database GUI Studio** built in **Rust** (`egui` / `eframe`) for Windows 11 — designed as a lightweight, visually enhanced alternative to DBeaver with zero JVM overhead.

## Supported Database Engines (36 Popular Engines — DBeaver & DataGrip Coverage)

- **Relational & Distributed SQL**: **PostgreSQL**, **MySQL**, **MariaDB**, **SQL Server (MSSQL)**, **Azure SQL**, **Oracle Database** (ORDS REST SQL / TNS), **Amazon Aurora PostgreSQL**, **Amazon Aurora MySQL**, **Supabase**, **Neon Postgres**, **Google AlloyDB**, **CockroachDB**, **TiDB**, **YugabyteDB**, **SingleStore**, and **Greenplum**
- **NoSQL, Document & Search (with SQL-to-NoSQL Querying & Interactive Document Tree)**: **MongoDB**, **AWS DocumentDB**, **Elasticsearch**, **OpenSearch**, **Apache CouchDB**, **Apache Cassandra / ScyllaDB**, **Amazon DynamoDB**, and **Redis / Valkey**
- **Analytical & Cloud Warehouses**: **ClickHouse**, **Snowflake** (SQL REST API v2), **Google BigQuery** (REST API v2), **Databricks SQL** (Statement Execution API), **Amazon Redshift**, **Trino / Presto**, and **DuckDB**
- **Time-Series, Graph & Embedded**: **TimescaleDB**, **QuestDB**, **InfluxDB**, **Neo4j Graph** (Cypher + SQL-to-Cypher), and **SQLite** (bundled zero-setup `rusqlite` + automatic **Sample E-Commerce Analytics Database**)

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
- **Data Transfer / Copy / Sync, Backup & Restore, Table Maintenance & User Management**
  - **DB-to-DB Data Copy & Sync (`COPY`)**: Copy single or multiple tables/collections within the same database (with custom prefix/suffix), within a connection, or **cross-engine between connections** (e.g. PostgreSQL ↔ MySQL ↔ SQL Server ↔ SQLite ↔ MongoDB), with or without indexes, and **Append**, **Clear & Replace**, or **Drop & Recreate** modes, plus **Saved Job Templates** for 1-click re-runs
  - **Backup & Restore (`COPY` → Backup / Restore)**: Export `.sql` dumps (schema + data + indexes) or `.json` collection archives, and execute `.sql` / `.json` restore scripts with stop-on-error control
  - **CSV / JSON File Import & Replace**: Import local `.csv` or `.json` files directly into any SQL table or MongoDB collection
  - **Safe Table Maintenance (`Tools ▾` & Right-Click Menu)**: **Clear Data (`DELETE ALL`)**, **Truncate**, **Reset Data & Auto-Increment/Sequence**, and **Drop Table / Collection** — always with an SQL preview confirmation dialog and Read-Only Guard
  - **Database Users & Roles Manager (`USR`)**: Inspect, create, grant/revoke privileges (`Read-Only`, `Read/Write`, `DB Admin`, `Superuser`), change passwords, and drop users across PostgreSQL, MySQL/MariaDB, SQL Server, and MongoDB
- **Pro DBA & Developer Power Suite**
  - **Schema & Row-Level Data Diff (`DIFF`)**: Compare tables, columns, indexes, FKs, and live rows across any two connections and generate 1-click **Migration SQL** or **Row Sync SQL**
  - **Visual Table & Index Designer**: Visually create/alter tables, columns, indexes, and foreign keys (plus MongoDB collections & indexes) with a live **DDL Preview** before applying
  - **Live Server Monitor & Session Manager (`MON`)**: Real-time KPI cards, active sessions & running queries, **1-click Kill Session**, table/collection disk-size breakdown, and 5-second Auto-Refresh across PostgreSQL, MySQL, SQL Server, MongoDB, and SQLite
  - **Mock / Synthetic Test Data Generator**: Smart column-type inference (names, emails, UUIDs, prices, timestamps, JSON, and live **Foreign Key sampling**) with sample preview and batch insert
  - **Visual Query Builder & Named SQL Parameters**: Build multi-table queries with automatic FK joins, aggregates, and `WHERE` rules, plus automatic inline input bars for `:param`, `@param`, and `$1` SQL parameters
  - **Enterprise Security & Authentication Suite**:
    - **Windows DPAPI Encrypted Password & Token Vault** (`CryptProtectData` at rest for passwords, API keys, and STS session tokens)
    - **Custom Root CA Bundles & mTLS Client Certificates** (`.pem`/`.crt` root bundles like AWS `rds-ca-bundle.pem` + `.pfx`/`.p12`/`.pem` client identities)
    - **SQL Server Windows Integrated (SSPI / NTLM) & Microsoft Entra ID (Azure AD) Token Auth** (manual or 1-click `az` CLI auto-fetch)
    - **AWS IAM RDS/Aurora Auth** (pure-Rust SigV4 temporary DB tokens, `~/.aws/credentials` named profiles, and STS `AWS_SESSION_TOKEN` for RDS & DynamoDB)
    - **MongoDB Atlas `mongodb+srv://` DNS SRV, `SCRAM-SHA-256` + `SCRAM-SHA-1` (AWS DocumentDB), Custom `authSource`, and X.509 mTLS**
    - **Cloud Warehouse & Search Auth**: **Elasticsearch/OpenSearch API Keys**, **GCP BigQuery Service Account JSON (auto RS256 JWT → OAuth2)**, and **Snowflake Key-Pair `.p8` RS256 JWT**
    - **Connection Folders & Color-Coded Tabs**, **Multi-Statement SQL Script Execution**, **Pinned Result Tabs**, and **SSH Jump-Host Tunneling**

## Local Docker Test Databases

Spin up real seeded **PostgreSQL 16** (`:5439`), **MySQL 8.4** (`:3309`), and **SQL Server 2022** (`:1439`) containers to test all 4 engines end-to-end:

```powershell
cd DataAnvil\docker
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
cd DataAnvil

# Run tests
cargo test

# Run in dev mode
cargo run

# Build optimized standalone Windows 11 executable
cargo build --release
```

The standalone executable is generated at `target\release\data_anvil.exe`.

## License & Copyright

Copyright (c) 2026 Sudesh.

Licensed under the [MIT License](LICENSE).
