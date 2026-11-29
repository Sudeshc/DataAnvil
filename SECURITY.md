# Security Policy

## Supported Versions

| Version | Supported |
| ------- | --------- |
| 1.0.x   | Yes       |
| < 1.0   | No        |

## Credential & Data Protection Architecture

- **At-Rest Secret Encryption**:
  - **Windows**: Saved passwords, API keys, OAuth/Bearer tokens, and AWS STS session tokens are encrypted using native Windows DPAPI (`CryptProtectData` / `CRYPTPROTECT_UI_FORBIDDEN`) bound to the current Windows user account (`enc:dpapi:`).
  - **macOS & Linux**: Secrets are encrypted with authenticated SHA-256-CTR + HMAC-SHA256 (`enc:ux1:`) using a `0600` user-private master key stored in the user's DataAnvil config directory.
- **Connection Export Safety**: Exporting connections to JSON always strips passwords, API keys, tokens, and AWS session tokens.
- **Read-Only Guard**: Per-connection Read-Only mode blocks mutating DML and DDL statements before execution.
- **TLS & mTLS**: Supports custom Root CA bundles (`.pem`/`.crt`), strict `VerifyCA` mode, and client certificate mTLS (`.pfx`/`.p12` and `.pem`).

## Reporting a Vulnerability

Please report security vulnerabilities responsibly by opening a private Security Advisory on [GitHub](https://github.com/Sudeshc/DataAnvil/security/advisories/new) rather than a public issue. Include reproduction steps and affected database engine / platform details.
