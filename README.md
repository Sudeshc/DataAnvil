# DataForge

A blazing-fast, native **Universal Database GUI Studio** built in **Rust** (`egui` / `eframe`) for Windows 11 — designed as a lightweight, visually enhanced alternative to DBeaver with zero JVM overhead.

## Supported Database Engines

- **SQLite** — Bundled zero-setup engine (`rusqlite`) + automatic first-run **Sample E-Commerce Analytics Database** with 6 relational tables, foreign keys, views, and JSON columns
- **PostgreSQL** — Native async driver (`tokio-postgres`) with Windows Schannel TLS/SSL
- **MySQL / MariaDB** — Native driver (`mysql`) with Windows Schannel TLS/SSL
- **Microsoft SQL Server (MSSQL)** — Pure-Rust TDS driver (`tiberius`) with Windows Schannel TLS/SSL

## Key Features & Visual Enhancements

- **DBeaver-Style Database Navigator & Dedicated Table Browser**
  - Clean collapsible tree (`Connections`, `Tables`, `Views`, `Relationships`) with instant search
  - Click any table to open a dedicated **Table Viewer Tab** with **Data** (visual `WHERE` filter + row limit), **Columns & Keys** (PK/FK badges, nullable, defaults, clickable incoming/outgoing FK navigation), **Auto-Charts**, **Profiler**, and **JSON** sub-tabs
  - Draggable horizontal splitter between the SQL Editor and Results Grid, plus a clean bottom status bar
- **Visual Connection Manager Wizard**
  - Visual database engine picker cards (**PostgreSQL**, **MySQL / MariaDB**, **SQL Server**, **SQLite**) and tabbed **General** / **SSL & Safety** / **SSH Tunnel** / **Paste URI** settings
  - **1-Click Docker Dev Stack** preset + **Environment Safety Guardrails** (`PRODUCTION`, `STAGING`, `DEV`, `LOCAL`) and **Read-Only Guard**
- **Interactive Visual ER Diagram**
  - Auto-generated schema graph with draggable table/view cards, zoom & pan, curved Bezier foreign-key connectors (`PK` / `FK` badges), auto-layout, relationship highlighting, and 1-click **Query Table**
- **Instant Auto-Charts & Column Data Profiler**
  - Switch any SQL result directly into **Vertical Bar**, **Horizontal Bar**, **Line / Trend**, or **Donut Share** charts with automatic X/Y metric detection
  - Built-in **Column Data Profiler** showing completeness %, null count, distinct values, min/avg/max numeric stats, and top value frequencies
- **Multi-Tab SQL Workbench & Data Grid Power Tools**
  - Custom SQL syntax highlighting, context-aware schema autocomplete, SQL Formatter (`Ctrl+Shift+F`), Query Execution Plan (`EXPLAIN`), Query History, and Saved Snippets
  - Virtualized sortable & filterable grid, inline cell editing, row insert/delete with SQL preview before commit, **Cell / JSON Inspector**, and export to **CSV**, **JSON**, **SQL `INSERT`s**, and **Markdown**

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
