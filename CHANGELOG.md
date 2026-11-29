# Changelog

All notable changes to **DataAnvil** are documented in this file.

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
