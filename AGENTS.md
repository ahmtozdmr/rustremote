# AGENTS.md — RustRemote

Concise reference for AI agents (Gemini Carbon/Helium/Hydrogen, Claude Opus/Sonnet/Pro) working on RustRemote. Keep edits minimal and token-efficient.

## Project Overview

**RustRemote** is an open-source, Rust-based mRemoteNG successor. Existing vaults and installs depend on these names, so do not change them: `org.rustremote.app` identifier/data dir, `rustremote.db`, keyring service `RustRemote`, `.rustbackup` (magic `RRBACKUP`), the MSI `upgradeCode` and the encryption texts in `cipher.rs` / `vault.rs`. Stack:
- **UI**: Tauri v2 + React/TypeScript + Tailwind CSS + `xterm.js` (GPU-accelerated)
- **Runtime**: Tokio (async)
- **Storage**: SQLite via `rusqlite` (`bundled` feature)
- **Security**: Argon2id KDF + AES-256-GCM + OS Keyring (Windows Credential Manager)
- **Hybrid Dev Environment**: Core crates built/tested on **WSL Debian 13**; Tauri v2 UI & `.exe`/`.msi` builds on **native Windows**.

## Workspace & Crate Responsibilities (Strict DAG)

| Crate | Path | Allowed Internal Deps | Scope |
|---|---|---|---|
| `rustremote-core` | `crates/core` | _(none)_ | Pure domain models: tree/folder nodes, inheritance engine (incl. `auto_open_sftp`), protocol configs (SSH/SFTP/RDP/VNC/Web; `Telnet` only loads old records), snippets, health-check types. **Zero I/O, DB, GUI, or protocol deps.** |
| `rustremote-crypto` | `crates/crypto` | `rustremote-core` | Argon2id KDF, AES-256-GCM encryption, `zeroize` secret wrappers, OS Keyring trait + Windows Credential Manager & in-memory test backend. |
| `rustremote-storage` | `crates/storage` | `rustremote-core`, `rustremote-crypto` | SQLite (`rusqlite` bundled), schema migrations, encrypted CRUD repositories. |
| `rustremote-importer` | `crates/importer` | `rustremote-core` | mRemoteNG `confCons.xml` parser and legacy password decryption. Keep legacy crypto isolated here, NOT in `rustremote-crypto`. |
| `rustremote-proto-ssh` | `crates/proto-ssh` | `rustremote-core` | SSH2 (`russh`), multiplexed SFTP (`russh-sftp` channel over existing SSH session — zero extra connection), auto-reconnect, ping/port health probes. |
| `rustremote-proto-rdp` | `crates/proto-rdp` | `rustremote-core` | Hybrid RDP: **Mode A** embedded pure-Rust (`IronRDP`), **Mode B** external/native wrapper (`mstsc.exe`). |
| `rustremote-proto-vnc` | `crates/proto-vnc` | `rustremote-core` | Embedded VNC client (`vnc-rs`). |
| `rustremote-app` | `src-tauri` | all 7 `rustremote-*` | Thin Tauri v2 IPC/UI adapter only (no domain/protocol logic). Owns session registry, WebView2 isolated tabs (per-tab self-signed SSL bypass), and external Chrome `--app=` launcher. |

## Coding & Security Standards

- **Errors**: No `.unwrap()` or `.expect()` in non-test library code. Use `thiserror` for crate-level error enums.
- **Secrets**: Wrap passwords, keys, and master keys in `zeroize` types. Never log plaintext credentials, private keys, or decrypted XML.
- **Database**: Always use `rusqlite` with `bundled` feature for frictionless WSL + Windows builds.
- **Async**: Use `tokio`. Avoid blocking calls on async executor threads (`spawn_blocking` if needed).
- **WSL Testability**: Every crate under `crates/*` must compile and pass unit tests headlessly on WSL Debian 13 (use trait-based mocks/in-memory keyring in tests).
- **Scope Discipline**: Do not modify unrelated crates. Keep changes scoped to the active `ROADMAP.md` milestone. Add external dependencies to `[workspace.dependencies]` only in the phase that uses them. Internal deps listed in the table are *allowed*, not mandatory — add them to a crate's Cargo.toml only once the code uses them (avoids `unused_dependencies` warnings).
- **License**: Workspace default is `MIT OR Apache-2.0` (confirm before changing); texts in `LICENSE-MIT` and `LICENSE-APACHE`.

## Build & Test Commands

**WSL Debian 13 (core crates — `default-members` excludes `src-tauri` automatically):**

Prereqs: rustup stable (+clippy, rustfmt) and `sudo apt install build-essential pkg-config`.
```bash
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

**Native Windows (full desktop app):**

Prereqs: Node.js 20+, WebView2 runtime (Windows 10/11 has it). The Tauri CLI comes from the root `package.json` (`@tauri-apps/cli`), so no `cargo install` is needed. Always start it through npm: npm puts Node on `PATH` for the `beforeDevCommand` hook (`cargo tauri dev` can fail with "'npm' is not recognized").
```powershell
npm run setup                # once: root + ui/ dependencies
cargo check --workspace
npm run dev                  # = tauri dev, from the repo root
npm run build                # = tauri build (.msi / NSIS installer)
```

**UI only (WSL or Windows):** `npm --prefix ui run build` (type-check + Vite build) and `npm --prefix ui run check` (en/tr dictionaries, leftover untranslated text, library versions shown in About), and `npm --prefix ui test` (UI logic without a DOM in `ui/tests`, Node 22.18+; tested modules may only have type-only imports). The frontend lives in `ui/` (Vite + React + TS + Tailwind 4 + xterm.js) and only talks to Rust through `ui/src/api.ts`.

## Model Handoff Protocol

1. Read this file and the **Aktif Durum** section at the top of `ROADMAP.md` first — do not rescan unchanged crates.
2. Complete one milestone/task cleanly and verify with the commands above.
3. Before ending your turn, update checkboxes and the handoff summary in `ROADMAP.md` (done, in progress, next step, known blockers).
4. Never commit unless explicitly asked.
