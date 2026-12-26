# s3fast

**s3fast** is a fast, native, multi-account desktop S3 browser written in 100% Rust — powered by **GPUI** (GPU-accelerated UI) and the official **AWS SDK for Rust** (`aws-sdk-s3` + `tokio`).

It works out of the box with **AWS S3**, **Cloudflare R2**, **MinIO**, **Wasabi**, **Backblaze B2**, **DigitalOcean Spaces**, and any S3-compatible endpoint.

## Download

Pre-built binaries for Windows, Linux, and macOS are available on the [GitHub Releases](https://github.com/boolb/s3fast/releases/latest) page.

## Features

- **GPU-Accelerated Native UI**: Built with Rust + GPUI, featuring an integrated custom titlebar, dark/light themes, multi-tab browsing, and side-by-side Split View.
- **Multi-Account & Fast Onboarding**: Connect to multiple providers simultaneously with automatic color tags, connection testing, Smart Paste from clipboard (AWS SSO/STS env vars, INI, IAM CSV, JSON), quick region chips, Cloudflare R2 Account ID auto-expansion, account duplication, and multi-source import (**AWS CLI**, **rclone**, **WinSCP**, **AWS IAM CSV**).
- **Expandable TreeTable Browser**: Browse buckets and nested prefixes inline like a file explorer, with lazy loading, sorting, instant local filtering, and server-side S3 prefix search.
- **High-Speed Resumable Transfers**:
  - Multipart parallel downloads and uploads with configurable concurrency, chunk size, and retries.
  - Crash-safe transfer persistence (`transfers.json`) with part-level resume and ETag validation.
  - Drag & Drop files and folders directly from your OS file manager into any bucket or prefix.
- **Everyday S3 Workflows**:
  - Create/delete buckets and folders, upload/download files & folders, rename/move/copy objects server-side, recursive delete.
  - Configurable Presigned URL generator (`15 min`, `1 hour`, `6 hours`, `24 hours`, `7 days`).
  - Object Properties inspector (`HeadObject`) with inline preview for text, JSON, YAML, code, and log files (first 64 KB).
- **OS Keyring Security**: Secret Access Keys and Session Tokens are stored **exclusively** in your platform's native credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service via pure-Rust `zbus`) and are never written to `accounts.json` or any other file on disk.
- **Windows System Tray & Session Restore**: Optional minimize-to-tray with live transfer speed/status badges and automatic session restore on reopen.
- **Multi-Language (i18n)**: Instant live switching between **English**, **Português (BR)**, and **Español**.
- **Built-in Auto-Updater**: Checks GitHub Releases (automatically on startup or manually in Settings), displays release notes, verifies downloads against `SHA256SUMS.txt`, and performs an atomic self-update with automatic restart.

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+Click` / `Middle-Click` | Open account, bucket, or folder in a new tab |
| `Middle-Click` (on tab) / `Ctrl+W` | Close active tab |
| `Double-Click` | Expand/collapse bucket or folder, or download file |
| `Ctrl+F` / `Cmd+F` | Focus filter input |
| `F5` / `Ctrl+R` / `Cmd+R` | Refresh current tree |
| `Esc` | Clear filter/selection or close active dialog |

## Architecture

```
crates/
├── s3fast-core/   # AWS S3 pool, region auto-resolution, multipart transfer engine,
│                  # OS keyring secrets, JSON config/session persistence, multi-source importers
└── s3fast-ui/     # GPUI desktop UI, custom TitleBar, TreeTable, Settings & Object dialogs,
                   # i18n catalog, Windows native system tray
```

## Building from Source

Requires Rust **1.88+** (Edition 2024).

### Windows

```powershell
cargo build --release -p s3fast-ui
.\target\release\s3fast.exe
```

### Linux (Ubuntu / Debian)

Install system dependencies required by GPUI (Vulkan/Wayland/X11) and native file dialogs (`rfd`):

```bash
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev \
  libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libgtk-3-dev

cargo build --release -p s3fast-ui
./target/release/s3fast
```

A desktop entry is included at [`packaging/linux/s3fast.desktop`](packaging/linux/s3fast.desktop).

### macOS

```bash
cargo build --release -p s3fast-ui
./target/release/s3fast
```

## Running Tests

```bash
cargo test --workspace
```

## Configuration & Data Locations

| Platform | Directory |
|---|---|
| Windows | `%APPDATA%\s3fast\` |
| macOS | `~/Library/Application Support/s3fast/` |
| Linux | `$XDG_CONFIG_HOME/s3fast/` or `~/.config/s3fast/` |

Files stored in this directory:
- `accounts.json` — Account metadata and transfer settings (secrets are stored exclusively in the OS keyring and are never written to disk).
- `session.json` — Theme, language, tray preference, and open tabs.
- `transfers.json` — Persistent transfer queue state (contains no credentials).

## License

Licensed under the [MIT License](LICENSE).
