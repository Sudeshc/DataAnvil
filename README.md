# DataForge

A blazing-fast, native **Universal Database GUI Studio** built in **Rust** (`egui` / `eframe`) for Windows 11 — designed as a lightweight, visually enhanced alternative to DBeaver with zero JVM overhead.

## Supported Database Engines

- **SQLite** — Bundled zero-setup engine (`rusqlite`) + automatic first-run **Sample E-Commerce Analytics Database** with 6 relational tables, foreign keys, views, and JSON columns
- **PostgreSQL** — Native async driver (`tokio-postgres`) with Windows Schannel TLS/SSL
- **MySQL / MariaDB** — Native driver (`mysql`) with Windows Schannel TLS/SSL
- **Microsoft SQL Server (MSSQL)** — Pure-Rust TDS driver (`tiberius`) with Windows Schannel TLS/SSL

## Key Features & Visual Enhancements

- **Interactive Visual ER Diagram**
  - Auto-generated schema graph with draggable table/view cards, zoom & pan, curved Bezier foreign-key connectors (`PK` / `FK` badges), auto-layout, relationship highlighting, and 1-click **Query Table**
- **Instant Auto-Charts & Column Data Profiler**
  - Switch any SQL result directly into **Vertical Bar**, **Horizontal Bar**, **Line / Trend**, or **Donut Share** charts with automatic X/Y metric detection
  - Built-in **Column Data Profiler** showing completeness %, null count, distinct values, min/avg/max numeric stats, and top value frequencies
- **Multi-Tab SQL Workbench**
  - Custom SQL syntax highlighting (Dark & Light Windows 11 Studio themes)
  - Context-aware schema autocomplete (`table.column`, tables, views, keywords, functions)
  - Built-in SQL Formatter (`Ctrl+Shift+F`), Query Execution Plan (`EXPLAIN`), Query History, and Saved Snippets
- **Pro Connection Manager**
  - **Smart URI Parser** (`postgres://`, `mysql://`, `mssql://`, `sqlite://`)
  - **Environment Safety Guardrails**: color-coded `PRODUCTION`, `STAGING`, `DEV`, and `LOCAL` badges + Production top warning banner
  - **Read-Only Guard**: client-side blocker for `INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`
  - **SSL/TLS Modes**, **SSH Port-Forwarding Tunnel** (`ssh -N -L`), **Test Connection** with live latency, and password-stripped JSON Export/Import
- **Data Grid Power Tools**
  - Virtualized sortable & filterable table, inline cell editing, row insert/delete with SQL preview before commit
  - **Cell / JSON Inspector** drawer with automatic JSON pretty-printing
  - Multi-format export to **CSV**, **JSON**, **SQL `INSERT`s**, and **Markdown** (save or copy)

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
