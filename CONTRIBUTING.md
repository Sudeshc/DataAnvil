# Contributing to DataAnvil

Thank you for your interest in contributing to **DataAnvil**!

## Development Prerequisites

- **Rust** (stable toolchain, edition 2021)
- **Windows 10/11**, **macOS 13+**, or **Linux** (with GTK3 + OpenSSL dev headers)
- **Docker** (optional — only needed to run live multi-engine integration tests in `docker/`)

## Building & Running Locally

```bash
# Check formatting and clippy (zero warnings enforced)
cargo clippy --all-targets -- -D warnings

# Run unit tests
cargo test

# Run the GUI studio in release mode
cargo run --release
```

## Running Live Docker Integration Tests

```bash
docker compose -f docker/docker-compose.yml up -d
cargo test live_docker -- --ignored --test-threads=1 --nocapture
```

## Pull Request Guidelines

1. Keep `cargo clippy --all-targets -- -D warnings` completely clean.
2. Add unit tests for new parsers, SQL generators, auth helpers, or wire protocols.
3. Include the standard SPDX header at the top of new source files:
   ```rust
   // Copyright (c) 2026 Sudesh
   // SPDX-License-Identifier: MIT
   ```
4. Never commit real database credentials, private keys, or `.env` files.
