# Changelog

All notable changes to **DataAnvil** are documented in this file.

## [1.3.0] - 2026-12-30

### Added
- **Native Pure-Rust Oracle 11g–23ai Driver (`src/db/oracle.rs`)**:
  - Replaced the port 1521 TCP stub with **`oracle-thin` 0.1.1** (pure Rust, zero Instant Client / OCI / C SDK needed) supporting **Oracle 11g (11.2), 12c, 18c, 19c, 21c, and 23c/23ai** over TCP/TCPS.
  - Supports **Service Name**, **SID**, **TNS Descriptor (`(DESCRIPTION=...)`)**, **`tnsnames.ora` Alias** (with one-click `Pick alias...` dropdown), **Oracle Cloud `Wallet_*.zip` auto-extraction** (`ewallet.pem` + `tnsnames.ora`), administrative privileges (`SYSDBA`, `SYSOPER`, `SYSBACKUP`, `SYSDG`, `SYSKM`, `SYSASM`, `SYSRAC`), proxy users (`proxy[target]`), DRCP (`SERVER=POOLED`), multi-host failover, and JDBC-style lazy metadata (`ALL_USERS` → `ALL_TABLES`/`ALL_VIEWS` → `ALL_TAB_COLUMNS`).
  - Proper PL/SQL semicolon handling (`is_plsql_block`) so `BEGIN ... END;`, `DECLARE ...`, and `CREATE OR REPLACE PROCEDURE/FUNCTION/TRIGGER/PACKAGE` keep their required trailing `;`.
- **Universal External JDBC Driver Bridge & One-Click Driver Manager (`src/db/jdbc.rs`)**:
  - Added `DriverMode::Jdbc` (`DataAnvilJdbcBridge.java` over stdin/stdout JSON-lines with recursive JSON parsing, CLOB/BLOB extraction, `setQueryTimeout`, and `setAutoCommit(true)`).
  - Supports **one-click official JDBC driver downloads** from Maven Central (`ojdbc11`, `postgresql`, `mysql-connector-j`, `mariadb-java-client`, `mssql-jdbc`, `trino-jdbc`, `snowflake-jdbc`, `clickhouse-jdbc`, `duckdb_jdbc`, `sqlite-jdbc`) with ZIP magic-byte verification into `%APPDATA%\DataAnvil\jdbc\drivers\`.
- **InfluxDB 2.x Flux API (`/api/v2/query`)**:
  - Added native Flux query routing, `/api/v2/buckets` discovery, and an annotated CSV parser alongside InfluxDB 1.x InfluxQL.
- **New `Driver & Advanced` Connection Wizard Tab & Upgraded URI/JDBC Parser**:
  - Added a 5th tab (`Driver & Advanced`) with Driver Mode, Oracle Wallet/Proxy/DRCP, SQL Server Named Instance, Cloud Warehouse/Role/Schema/Location, HTTP Path Prefix, Failover Hosts, Replica Set, JDBC Driver Manager, DuckDB CLI path override, `verify-full` hostname toggle, and a DBeaver-style **Custom Driver Properties** key/value editor.
  - Parses `jdbc:oracle:thin:...`, `jdbc:sqlserver://host\INST;...`, raw `(DESCRIPTION=...)`, multi-host `mongodb://`/`postgres://`/`mysql://`/`mariadb://`, `oracle+tcps://`, `http(s)://.../ords/...`, and unknown `jdbc:...` URLs.

### Fixed
- **SQL Server**: Honored custom `ca_cert_path` (`trust_cert_ca`), added **Named Instance (`host\INSTANCE`)** UDP 1434 Browser resolution, and added graceful legacy TLS 1.0/1.1 fallback under `SslMode::Prefer`.
- **PostgreSQL & MySQL/MariaDB**: Smart engine-appropriate default maintenance DB fallback (`defaultdb`, `yugabyte`, `qdb`, `dev`, `postgres`, username), multi-host failover, `application_name`, `verify_hostname` separation, and stopped masking auth errors during TLS `Prefer` fallback.
- **MongoDB / DocumentDB, Redis & Cassandra**: Multi-host replica/contact-point failover, Redis auto-TLS on port `6380`, and Cassandra CQL v4 → v3 fallback for older clusters.
- **Cloud & REST Engines**: Respects `query_timeout_secs` for HTTP read timeouts, supports `url_path_prefix` behind reverse proxies, fixes Oracle ORDS `/_/sql` path & `ALL_USERS` discovery, adds Snowflake/Databricks/BigQuery async polling + warehouse/role/schema/location fields, ClickHouse Basic auth header, and Neo4j 3.x fallback + Aura Bearer tokens.
- **Security & Explorer**: Strips sensitive keys from `driver_properties` on connection export, percent-decodes `sqlite:///`/`duckdb:///` file paths, raises cold JVM/Oracle connect timeouts, and wires lazy schema expansion for Oracle & JDBC schemas in Explorer.

## [1.2.1] - 2026-12-09

### Added
- **JDBC-Style Lazy Metadata & Production Trino `StatementClientV1` Driver**:
  - Upgraded the Trino HTTP REST client (`src/db/extra_engines.rs`) to match `io.trino:trino-jdbc` `StatementClientV1`: adaptive backoff `nextUri` polling up to the configured query timeout, `Bearer`/`ApiKey`/Basic auth headers + `X-Trino-Source: DataAnvil`, `Accept-Encoding: identity`, chunked transfer decoding, `GET /v1/info` version discovery, and clean `DELETE nextUri` query cancellation on timeout.
  - Replaced eager N×M schema/table scanning on Connect with true JDBC `DatabaseMetaData` lazy drill-down (`SHOW CATALOGS` on connect → `SHOW SCHEMAS` on catalog expand → `information_schema.tables` / `SHOW TABLES` on schema expand → `SHOW COLUMNS` / `DESCRIBE` on table expand) for **Trino**, **Snowflake**, **Databricks**, and **BigQuery** — allowing clusters with 10+ catalogs and 5,000+ tables to connect in milliseconds without timing out.
  - **Resilient JDBC-Style Connect**: If initial metadata introspection times out or hits permission limits on a busy server, DataAnvil keeps the live connection open with a non-fatal warning toast so you can still execute SQL or click **Refresh**.
- **Streamlined DBeaver / Studio 3T Explorer Object View**:
  - Added a dedicated **3-level Catalog → Schema → Tables/Views → Columns** Explorer tree for Trino, Snowflake, and Databricks (supporting both `catalog/schema` and `catalog.schema` scoping and 3-part `"catalog"."schema"."table"` identifier quoting).
  - Added **smooth 60fps pagination** (`Showing 120 / N  [+200]  [All]`) with filter-first narrowing for schemas containing thousands of tables.
  - Tightened object tree density, styled inline row/size stats in muted monospace, and hid noisy empty `Indexes (0)` folders on engines without index metadata.

### Fixed
- **Trino Default Connection Database**: Left `Database` blank by default for new Trino profiles (previously hardcoded to `memory/default`) so all cluster catalogs are discovered automatically unless scoped.

## [1.2.0] - 2026-12-08

### Added
- **Modern Studio Unified UI & Workspace Redesign**:
  - Empty-by-default Studio startup canvas with symmetric Quick Action cards, universal closable workspace tabs (`Ctrl+W`, middle-click, `Close All`), horizontal scrollable tab strip, and single-row Unified Top Bar (`Ctrl+K` Command Bar, active connection switcher, Read-Only guard, Inspector toggle).
  - Multi-Connection Explorer Scope Switcher (`All` or focus any single connected server) and sharpened cross-OS fonts (Windows/macOS/Linux).
  - **4-View Data Switcher (`Table | Tree | JSON | Record`)**: Adds DBeaver-style Vertical Record View alongside Table Grid, Studio 3T Hierarchical Tree View, and Pretty JSON View, plus Live Auto-Refresh (`Off / 5s / 10s / 30s`) and FK Back/Forward (`←` / `→`) navigation.
- **MongoDB Stage-by-Stage Aggregation Pipeline Builder** (`src/agg_builder.rs`):
  - Visual multi-stage pipeline editor (`$match`, `$group`, `$project`, `$sort`, `$limit`, `$unwind`, `$lookup`, `$addFields`, `$count`) with per-stage **Preview** up to stage *N*, **Run Full Pipeline**, **Open in Shell**, and **Export Code**.
- **6-Language Query-to-Code Generator** (`src/codegen.rs`):
  - One-click driver code generation from SQL or MongoDB queries into **Python**, **Node.js**, **Rust**, **Go**, **Java**, and **C#**.
- **Universal Multi-Object Copy/Paste & NoSQL ↔ SQL Auto-Schema Engine**:
  - Multi-select (`Ctrl+Click`) and copy 1 or more tables/collections from the Explorer or Database Overview (`Ctrl+C` / `Ctrl+V`) and paste within the same DB, across DBs, or across different database engines via the **Paste Objects Modal** (Structure + Data or Structure Only, editable target names, index copying).
  - **Auto-Schema (NoSQL → SQL)** & **Auto-Document (SQL → NoSQL)**: Automatically infers SQL column types (`BOOLEAN`, `BIGINT`, `DOUBLE PRECISION`, `JSONB`/`LONGTEXT`/`NVARCHAR(MAX)`, `_id` PK) from schema-less NoSQL documents, auto-creates missing target schemas/databases, preserves SQL JSON/JSONB columns as true nested BSON sub-documents in MongoDB, and supports native Redis, Elasticsearch, and CouchDB targets.
  - **Paste JSON Row(s) / Document(s) Modal** & **Multi-Line Cell / JSON Popup Editor Modal** (`Format JSON`, `Minify JSON`, `Copy`, `Set NULL`, `Stage Update`).
- **Proper Multi-Database & Schema Hierarchy in Explorer**:
  - Blank-by-default `Database (optional)` in new connections so PostgreSQL, MySQL/MariaDB, SQL Server, MongoDB, ClickHouse, etc. display **all databases & schemas** unless a single database is explicitly chosen in the connection profile.
  - Full schema discovery including empty schemas (`pg_namespace`, `sys.schemas`), live database switching (`DbCommand::SwitchDatabase`) for PostgreSQL & SQL Server, and nested `Tables`, `Views`, and `Triggers` under their owning schema/database.
- **3-Subtab DBA Server Admin Console**:
  - **Sessions & Storage** (live active queries + `Kill` + disk share), **Databases Manager** (Create/Drop databases, Open Overview, Paste Objects), and **Server Variables & Config** (searchable server settings with click-to-copy).

### Fixed
- **SQL Server DMV Row Count Fan-Out**: Fixed 3× row count multiplication on SQL Server tables with `NVARCHAR(MAX)` / LOB columns by pre-aggregating `sys.allocation_units` by `container_id` before summing partition rows.
- **PostgreSQL Un-Analyzed Table Row Counts**: Joined `pg_stat_user_tables.n_live_tup` as an O(1) fallback so newly populated tables show real counts before `ANALYZE`.
- **27-Screen Live GPU UI Audit Fixes**: Resolved `egui` `horizontal_wrapped` + `right_to_left` layout collisions and vertical box expansion across Table Browser, SQL Workbench, Results Pane, Aggregation Builder, Document Tree Viewer, Connections Hub, Database Overview, Data Transfer, Server Admin, and Users & Roles; fixed `segmented_pill` ordering and Light Theme pill contrast; replaced missing-glyph non-BMP emojis.
- **Redis Quoted Schema Identifier Parsing**: Stripped quotes per segment on schema-qualified Redis queries (`"db0"."prefix"`).

## [1.1.2] - 2026-12-03

### Fixed
- **Column Profiler Grid & Top Values Distribution Layout**: Fixed `egui` horizontal layout inheritance inside `ui.horizontal_top` that caused the Profiler table headers/rows to split side-by-side and squished the right-hand `TOP VALUES DISTRIBUTION` panel.
- **Document-Aware Profiling**: Added `Object`, `Array`, `ObjectId`, and `Date` type detection badges, `.clip(true)` on all Profiler columns, and clean single-line JSON value previews with full-value hover tooltips and click-to-copy.

## [1.1.1] - 2026-12-03

### Added
- **Instant Connect & Lazy Per-Database Loading**: On large clusters with > 5 databases (e.g., 45+ AWS DocumentDB / MongoDB or MySQL databases), Connect returns immediately after listing all databases (< 500ms, no 32-DB cap) and lazy-loads each database's collections/tables on demand when expanded.
- **O(1) Record Count & Storage Size Badges (Zero Table Scans)**:
  - Fetches O(1) catalog/storage metadata across engines (`collStats` for MongoDB/DocumentDB, `pg_class.reltuples` + `pg_total_relation_size` for PostgreSQL, `information_schema.TABLES` for MySQL, `sys.partitions` + `sys.allocation_units` for SQL Server, `system.tables` for ClickHouse, `_cat/indices` for Elasticsearch/OpenSearch, `DescribeTable` for DynamoDB, `GET /{db}` for CouchDB).
  - Displays compact counts & sizes (`14.2K · 4.8 MB`) in the sidebar and Table Browser header with automatic background refresh on open and a one-click `↻` stats refresh button.
- **Hard Connect & Introspect Timeouts + Copyable Error Cards**:
  - 20-second hard connect timeout and 15-second hard introspection timeout across all 36 engines so connections can never spin indefinitely.
  - Persistent, copyable inline connection error cards in the sidebar with **Copy Error**, **Edit...**, and **Dismiss** actions.
- **Polished Connection Profile & Object Explorer**:
  - Removed redundant database-level `Indexes` folder (indexes live strictly under their owning table/collection).
  - Engine-aware field hints, smart auth-mode field visibility, and inline SSL/TLS + Save Credentials controls on the Main connection tab.

### Fixed
- Eliminated full-scan `count`, `find`, `_all_docs`, and `SELECT COUNT(*)` queries during Connect and database expansion.
- Fixed TLS SNI hostname when connecting through SSH tunnels across all drivers, and enabled TLS by default for AWS DocumentDB whenever `ssl_mode != Disable`.
- Added missing read/write/handshake timeouts in ClickHouse TLS, MSSQL `Client::connect`, MySQL, and OAuth HTTPS helpers, plus active local-port readiness polling for SSH tunnels.
- Replaced N+1 DuckDB CLI column queries with a single bulk `information_schema.columns` query and added 5-second discovery budgets to CouchDB, DynamoDB, Trino, BigQuery, and InfluxDB.

## [1.1.0] - 2026-12-03

### Added
- **Multi-Database & Multi-Schema Discovery Across All 36 Engines**:
  - **AWS DocumentDB & MongoDB**: Cluster-wide `listDatabases` discovery (with empty default database and stale-DB fallback), `listCollections` cursor pagination via `getMore`, `hello` -> `isMaster` handshake fallback for DocumentDB 3.6/4.0, cross-database qualified SQL queries (`SELECT * FROM "db"."collection"`), cross-database `EXPLAIN`, and shell commands (`SHOW DATABASES`, `SHOW COLLECTIONS`, `USE <db>`).
  - **AWS DocumentDB URI Auto-Detection**: Parses `tls=true`, `ssl=true`, `tlsCAFile`, `tlsCertificateKeyFile`, `tlsAllowInvalidCertificates`, percent-encoded credentials, and automatically detects `.docdb.amazonaws.com` / `.docdb-elastic.amazonaws.com` hosts.
  - **Google BigQuery**: Implemented REST API v2 dataset and table/view introspection (`/datasets` -> `/datasets/{id}/tables`).
  - **ClickHouse**: Multi-database introspection (`SHOW DATABASES` + all non-system DBs), `(database, table)` column keying, `ApiKey` / `BearerToken` / `None` auth modes, and unified custom CA / mTLS TLS connector.
  - **Trino / Presto, Snowflake, Databricks SQL, InfluxDB, Oracle ORDS & QuestDB**: Added multi-catalog/multi-schema/multi-database discovery, fixed Snowflake OAuth vs Key-Pair token header, fixed Databricks schema column extraction, added Oracle `user_views`/`user_tab_columns` + `FETCH FIRST N ROWS ONLY`, and added QuestDB `tables()`/`table_columns()` fallback.
  - **UI Object Explorer**: Collapsible database/schema grouping (including empty databases), `Server Databases` listing for single-DB SQL connections, and schema-aware index/FK matching with collision-free UI IDs.
- **Official 96x96 Brand Icons & Forged DataAnvil Logo**: Crisp official icons for all 36 engines and custom forged brand logo/ICO across the app and taskbar.
- **Live Multi-DB & Multi-Schema Integration Suite**: Verified against real Docker PostgreSQL 16, MySQL 8.4, SQL Server 2022, MongoDB 7 (DocumentDB wire mode), and Redis 7 servers.

### Fixed
- Fixed startup deadlock in `ui_app_logo` when loading textures inside `egui::Context::data_mut`.
- Fixed BSON command verb ordering for `getMore`, `authenticate`, `createIndexes`, `dropIndexes`, `updateUser`, and user management commands.
- Unified custom CA / mTLS TLS connector in CouchDB and Cassandra drivers.

## [1.0.0] - 2026-11-29

### Added
- **Cross-Platform Credential Vault & Paths**: Native Windows DPAPI (`enc:dpapi:`) plus macOS & Linux authenticated SHA-256-CTR + HMAC-SHA256 (`enc:ux1:`) vault backed by a `0600` user-private keyfile, alongside OS-standard config directories (`%APPDATA%\DataAnvil`, `~/Library/Application Support/DataAnvil`, `~/.config/DataAnvil`).
- **Live Query Cancellation & Configurable Timeouts**: Instant **Cancel (`Esc`)** button with server-side PostgreSQL cancellation (`CancelToken`) plus per-connection and toolbar query timeouts (`15s`–`300s` or unlimited).
- **4-Step Connection Diagnostics**: Clicking **Test Connection...** validates SSH Tunnel, TLS/Custom CA/mTLS certificates, Authentication & Handshake, and Server Introspection with color-coded `[PASS]` / `[SKIP]` / `[FAIL]` output.
- **Interactive Browser OAuth 2.0 PKCE SSO**: One-click **Sign in with Browser (OAuth PKCE)** loopback flow (`S256`) for Microsoft Entra ID (Azure SQL, SQL Server, PostgreSQL, MySQL), Google BigQuery, and Snowflake.
- **Workspace Session Persistence & Pinned Favorites**: Automatically saves and restores open SQL tabs, Dark/Light theme, query timeout, and ★ Favorite queries across restarts (`workspace.json`).
- **UX & Packaging Polish**:
  - `Help` menu with **Keyboard Shortcuts** reference (`Ctrl+Enter`, `Esc`, `Ctrl+T`, `Ctrl+S`, `Ctrl+Shift+F`, `Ctrl+Space`, `Ctrl+K`) and **About DataAnvil** modal.
  - `File → Save Active SQL Script... (Ctrl+S)` and live **CSV / JSON File Preview** inside the Import File wizard.
  - Embedded multi-resolution Windows `.ico` executable icon and `1.0.0.0` PE version metadata (`build.rs` + `winres`).
  - Cross-platform GitHub Actions CI (`ci.yml`), automated multi-OS release pipeline (`release.yml`), and Windows Inno Setup installer (`installer/DataAnvil.iss`).
- **Expanded Live Docker Smoke Tests**: Added Redis 7 alongside PostgreSQL 16, MySQL 8.4, SQL Server 2022, and MongoDB 7.

### Enterprise Auth Pack (included in 1.0.0)
- Custom Root CA bundles (`.pem`/`.crt`, e.g., AWS `rds-ca-bundle.pem`) & mTLS client certificates (`.pfx`/`.p12`, `.pem` cert + key).
- SQL Server Windows Integrated Auth (`SSPI` / `NTLM` with AD domain) & Microsoft Entra ID tokens.
- Pure-Rust AWS SigV4 RDS/Aurora IAM DB Auth tokens, `~/.aws/credentials` Named Profiles, and STS `AWS_SESSION_TOKEN`.
- MongoDB Atlas `mongodb+srv://` DNS SRV + TXT resolution, `SCRAM-SHA-1` (with automatic fallback for AWS DocumentDB), custom `authSource`, and `MONGODB-X509`.
- Elasticsearch / OpenSearch API Key & Bearer Token, Google BigQuery Service Account JSON (RS256 JWT → OAuth2), and Snowflake Key-Pair `.p8` RS256 JWT.

## [0.1.0] - 2026-11-28

### Initial Public Release
- Native Rust (`eframe`/`egui`) universal database studio supporting 36 SQL, NoSQL, analytical, time-series, graph, and cloud engines.
- Multi-connection Workbench, full-bleed DataGrid with inline editing & staged SQL commit preview, Auto-Charts, sortable Column Profiler Grid, Document Tree / Pretty JSON viewer, Visual ER Diagram, Schema & Data Diff + Migration SQL, Visual Table & Index Designer, Live Server Monitor & Session Manager, Backup/Restore, Mock Data Generator, Visual SQL Query Builder, and DB-to-DB Data Copy.
