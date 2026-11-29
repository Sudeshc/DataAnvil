<p align="center">
  <img src="assets/data_anvil_logo.png" width="112" height="112" alt="DataAnvil Logo" />
</p>

<h1 align="center">DataAnvil v1.0.0</h1>

<p align="center">
  <a href="https://github.com/Sudeshc/DataAnvil/actions/workflows/ci.yml"><img src="https://github.com/Sudeshc/DataAnvil/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/Sudeshc/DataAnvil/releases"><img src="https://img.shields.io/github/v/release/Sudeshc/DataAnvil" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT" /></a>
</p>

A blazing-fast, native **Universal Database Studio** built in **Rust** (`egui` / `eframe`) for **Windows, macOS, and Linux** — designed as a lightweight, zero-JVM alternative to DBeaver and DataGrip with enterprise security and full DBA tooling out of the box.

## Download & Install

Grab the latest pre-built release from [GitHub Releases](https://github.com/Sudeshc/DataAnvil/releases):

- **Windows 11 / 10 (x64)**:
  - **Installer**: `DataAnvil-v1.0.0-windows-x64-setup.exe` (Start Menu & optional Desktop shortcut, no admin required)
  - **Portable**: `DataAnvil-v1.0.0-windows-x64-portable.zip` (extract and double-click `data_anvil.exe`)
- **macOS (Apple Silicon)**: `DataAnvil-v1.0.0-macos-arm64.tar.gz`
- **Linux (x64)**: `DataAnvil-v1.0.0-linux-x64.tar.gz`
- Verify downloads against `SHA256SUMS.txt`.

## Supported Database Engines (36 Engines)

- **Relational & Distributed SQL**: **PostgreSQL**, **MySQL**, **MariaDB**, **SQL Server (MSSQL)**, **Azure SQL**, **Oracle Database** (ORDS REST SQL / TNS), **Amazon Aurora PostgreSQL**, **Amazon Aurora MySQL**, **Supabase**, **Neon Postgres**, **Google AlloyDB**, **CockroachDB**, **TiDB**, **YugabyteDB**, **SingleStore**, and **Greenplum**
- **NoSQL, Document & Search (with SQL-to-NoSQL Querying & Interactive Document Tree)**: **MongoDB**, **AWS DocumentDB**, **Elasticsearch**, **OpenSearch**, **Apache CouchDB**, **Apache Cassandra / ScyllaDB**, **Amazon DynamoDB**, and **Redis / Valkey**
- **Analytical & Cloud Warehouses**: **ClickHouse**, **Snowflake** (SQL REST API v2), **Google BigQuery** (REST API v2), **Databricks SQL** (Statement Execution API), **Amazon Redshift**, **Trino / Presto**, and **DuckDB**
- **Time-Series, Graph & Embedded**: **TimescaleDB**, **QuestDB**, **InfluxDB**, **Neo4j Graph** (Cypher + SQL-to-Cypher), and **SQLite** (bundled zero-setup `rusqlite` + automatic **Sample E-Commerce Analytics Database**)

## Highlights & Feature Suite

- **Modern Multi-Connection Workbench**
  - Clean 2-tier **Top Menu Bar (`File | Database | Tools | View | Help`)** + horizontal workspace navigation bar
  - Run **2–4+ simultaneous live connections** across engines with connection folders, custom tab colors, environment safety chrome (**LOCAL / DEV / STAGING / PROD**), and **Read-Only Guard**
  - **Workspace Session Persistence**: automatically remembers open SQL tabs, Dark/Light theme, query timeout, and **★ Favorite Queries** across restarts
  - **Live Query Cancellation & Configurable Timeouts**: instant **Cancel (`Esc`)** button (with server-side PostgreSQL `CancelToken` abort) plus per-connection and toolbar timeouts (`15s`–`300s` or unlimited)
  - **4-Step Connection Diagnostics**: **Test Connection...** validates SSH Tunnel, TLS/Custom CA/mTLS certificates, Authentication & Handshake, and Server Introspection with `[PASS]` / `[SKIP]` / `[FAIL]` telemetry
- **Full-Bleed DataGrid, Charts, Profiler & Document Explorer**
  - Edge-to-edge DataGrid with solid always-visible horizontal & vertical scrollbars, visual multi-rule filter builder, inline staging edits with SQL preview confirmation, clickable `→` Foreign Key jump, and Vertical Row Inspector
  - **Instant Auto-Charts** (Bar, Horizontal Bar, Line, Donut), scalable **Sortable Column Profiler Grid + Top Values Distribution**, **Document Tree / Pretty JSON** viewer, and **Export** to CSV, JSON, SQL `INSERT`s, and Markdown
- **Pro DBA & Developer Power Suite**
  - **Interactive Visual ER Diagram** with Bezier FK links, zoom/pan, auto-layout, and 1-click table query
  - **Schema & Row-Level Data Diff** with 1-click **Migration SQL** and **Row Sync SQL** generation
  - **Visual Table & Index Designer** (SQL tables + MongoDB collections) with live DDL preview
  - **Live Server Monitor & Session Manager** with real-time KPIs, table disk sizes, 5s auto-refresh, and 1-click **Kill Session**
  - **DB-to-DB Cross-Engine Data Copy & Sync**, **Saved Job Templates**, **SQL/JSON Backup & Restore**, **CSV/JSON File Import with Live Preview**, **Mock Test Data Generator** (with FK sampling), **Visual Query Builder + Named Parameters**, and **Database Users & Roles Manager**
- **Enterprise Security & Authentication Suite**
  - **Cross-Platform Encrypted Credential Vault**: Windows DPAPI (`CryptProtectData`) on Windows; authenticated SHA-256-CTR + HMAC-SHA256 (`0600` user-private master key) on macOS & Linux
  - **Interactive Browser OAuth 2.0 PKCE SSO** (`S256` loopback flow) for **Microsoft Entra ID**, **Google BigQuery**, and **Snowflake**
  - **Custom Root CA Bundles & mTLS Client Certificates** (`.pem`/`.crt` root bundles like AWS `rds-ca-bundle.pem` + `.pfx`/`.p12`/`.pem` client identities)
  - **SQL Server Windows Integrated (SSPI / NTLM)** & **Microsoft Entra ID** (Browser PKCE, `az` CLI, or pasted token)
  - **AWS IAM RDS/Aurora Auth** (pure-Rust SigV4 15-min temporary tokens, `~/.aws/credentials` Named Profiles, and STS `AWS_SESSION_TOKEN` for RDS & DynamoDB)
  - **MongoDB Atlas `mongodb+srv://` DNS SRV + TXT**, `SCRAM-SHA-256` + `SCRAM-SHA-1` (AWS DocumentDB), custom `authSource`, and **X.509 mTLS**
  - **Elasticsearch / OpenSearch API Key & Bearer Token**, **GCP BigQuery Service Account JSON (RS256 JWT → OAuth2)**, **Snowflake Key-Pair `.p8` RS256 JWT**, and **SSH Jump-Host Tunneling**

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Enter` or `F5` | Execute active SQL / NoSQL query or script |
| `Escape` | Cancel currently running query |
| `Ctrl+T` | Open new SQL script tab |
| `Ctrl+S` | Save active SQL script to `.sql` file |
| `Ctrl+Shift+F` | Format SQL |
| `Ctrl+Space` | Toggle schema autocomplete |
| `Ctrl+K` | Open Global Quick Jump Palette |

## Local Docker Test Stack (5 Real Engines)

Spin up seeded **PostgreSQL 16** (`:5439`), **MySQL 8.4** (`:3309`), **SQL Server 2022** (`:1439`), **MongoDB 7** (`:27019`), and **Redis 7** (`:6379`):

```powershell
cd docker
docker compose up -d --wait

cd ..
cargo test live_docker -- --ignored --test-threads=1 --nocapture
```

## Building from Source

```bash
# Lint (zero warnings enforced)
cargo clippy --all-targets -- -D warnings

# Run unit tests
cargo test

# Build optimized release executable
cargo build --release
```

On Windows, the release binary is built at `target\release\data_anvil.exe` (with embedded icon & version metadata). See [CHANGELOG.md](CHANGELOG.md), [CONTRIBUTING.md](CONTRIBUTING.md), and [SECURITY.md](SECURITY.md) for more details.

## License & Copyright

Copyright (c) 2026 Sudesh.

Licensed under the [MIT License](LICENSE).
