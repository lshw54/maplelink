<p align="center">
  <img src="icons/128x128.png" width="80" />
</p>

<h1 align="center">MapleLink</h1>

<p align="center">A pure native Rust + GPUI third-party Beanfun launcher</p>

<p align="center">
  <a href="https://github.com/lshw54/maplelink/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/lshw54/maplelink/ci.yml?label=CI" alt="CI" /></a>
  <a href="https://github.com/lshw54/maplelink/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/lshw54/maplelink/build.yml?label=build" alt="Build" /></a>
  <a href="https://github.com/lshw54/maplelink/releases/latest"><img src="https://img.shields.io/github/v/release/lshw54/maplelink?include_prereleases&label=version" alt="Version" /></a>
  <a href="https://github.com/lshw54/maplelink/releases"><img src="https://img.shields.io/github/downloads/lshw54/maplelink/total" alt="Downloads" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License" /></a>
  <a href="https://lshw54.github.io/maplelink/"><img src="https://img.shields.io/badge/website-maplelink-e11d48" alt="Website" /></a>
  <a href="https://discord.gg/uUn9aAm9ww"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Discord" /></a>
</p>

<p align="center">
  <a href="https://lshw54.github.io/maplelink/">Website</a> · <a href="https://lshw54.github.io/maplelink/download">Download</a> · <a href="https://lshw54.github.io/maplelink/guide">Getting Started</a> · <a href="https://lshw54.github.io/maplelink/faq">FAQ</a> · <a href="#features">Features</a> · <a href="#development">Dev Guide</a> · <a href="README.md">繁體中文</a>
</p>

---

⚠️ **This is NOT an official Gamania product.** Use at your own risk. Make sure you trust where you got this from.

📖 Downloads, the getting-started guide and the FAQ all live on the **[official website](https://lshw54.github.io/maplelink/)**.

> **📢 Parallel Development Notice (Project Status)**
>
> This project is developed **in parallel** with the original **[Beanfun](https://github.com/pungin/Beanfun)**, to give players a more flexible choice. The two projects have distinct goals:
> - **MapleLink (this project)**: Built purely for *MapleStory* players. Powered by a pure native Rust + GPUI architecture, it serves as the proving ground for **new tech experiments** and **fast triage of login issues**.
> - **Beanfun**: Aims to support **all Gamania titles**, with continued optimization and broad, high-compatibility coverage of the whole ecosystem.
>
> Details: [About the parallel development of Beanfun and MapleLink (pungin/Beanfun#323)](https://github.com/pungin/Beanfun/issues/323)

## Why MapleLink?

The original [Beanfun launcher](https://github.com/pungin/Beanfun) served well but was showing its age (.NET WinForms, hard to maintain and extend). MapleLink is a ground-up rewrite that has evolved into a **pure native Rust desktop app**:

- **100% Pure Rust + GPUI** — Built on Zed's [GPUI](https://www.gpui.rs/) GPU-accelerated UI framework (DirectX 11). Zero Tauri, zero React/JS bundle, zero WebView2 on startup — a single portable ~10.4 MB executable with low memory usage and instant startup.
- **Unified native architecture** — Session management, OTP, account parsing, locale hook DLL injection, client download/verification, and process control all run directly in Rust with zero cross-language IPC overhead.
- **Lazy on-demand WebView2 popups** — Everyday logins and launches never touch WebView2. Native Win32 WebView2 COM popups are created only when opening GamaPass, reCAPTCHA, top-up pages, or the built-in Beanfun browser.
- **Clean Architecture** — `ui/` (GPUI) → `commands/` → `core/` → `services/` → `models/`. Structured to stay maintainable and testable as features grow.
- **Settings and credentials kept apart** — Settings live in `config.ini`; saved credentials are Windows DPAPI-encrypted in `accounts.dat`, with optional Argon2id + AES-256-GCM encrypted backup export/import. One layout for HK and TW.

## Features

| Category | Feature | Details |
|----------|---------|---------|
| 🔐 Auth | Account/password | Per-region password saving |
| | TOTP verification | Two-factor auth for HK region |
| | QR Code login | Scan-to-login for TW region |
| | GamaPass login | TW region GamaPass authentication with password manager extensions & incognito mode |
| | Advance Check | Automatic CAPTCHA handling |
| 🍁 Classic | Classic login | Sign in to MapleStory Classic with an HK account or TW GamaPass |
| | One-click launch | Completes the SSO and starts the game via Nexon Game Manager — no manual prompt |
| | Readiness check | Detects whether NGM is installed; offers a download or a manual path if not |
| 👥 Accounts | Multi-account | Account list, context menu, drag reorder, custom names |
| | Multi-session | Log into multiple accounts simultaneously, cross-region |
| | Direct launch | Start the game from login page without signing in |
| 🎮 Launch | One-click OTP | Auto-copy or auto-paste into game window |
| | Native locale hook | Embedded **MapleLE** (`maple_le.dll`) injection (zh-TW locale, IME fixes, built-in anti-cheat exclusions) |
| | Block auto-update | Optionally kill Patcher.exe on launch |
| 📦 Client | Client Manager | Dedicated GPUI window for game client downloads, delta updates, resume, and SHA-256 verification |
| 🌐 Web | Beanfun browser | On-demand Win32 WebView2 popup with address bar, history, and shortcuts — one sign-in reaches official & event pages |
| 🌍 Region | HK + TW | Full support for both regions |
| 🎨 UI | Themes & layout | Dark / Light / System themes, Standard / Compact mode, system tray, software rendering fallback |
| | Languages | English, 繁體中文, 简体中文 (compiled into the binary, zero disk I/O) |
| | DPI-aware | Native PerMonitorV2 DPI scaling, crisp on HiDPI displays |
| 🔄 Update | Auto-update | Via GitHub Releases with Minisign signature verification, proxy detection, and fallback |
| | Download progress | Speed, percentage, background download, restart later |
| 🛠 Tools | Debug console | Dedicated GPUI window with real-time logs, sensitive data masking, filter/search/copy |
| | Accelerator-friendly | Compatible with UU and other game accelerators, built-in local proxy & SSL tolerance |

## Getting Started

**Requirements:** Windows 10 / 11 (64-bit)
> The main UI runs natively on GPUI (DirectX 11, with software-rendering fallback) — **no WebView2 is required for normal account, QR, or TOTP logins**. [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (pre-installed on Windows 11) is only needed for on-demand web popups such as GamaPass, reCAPTCHA, or the built-in Beanfun browser.

1. Grab the latest build from the [download page](https://lshw54.github.io/maplelink/download), or straight from [GitHub Releases](../../releases/latest)
2. Unzip and run `maplelink.exe` — nothing to install

First time here? Walk through the [getting-started guide](https://lshw54.github.io/maplelink/guide); if something goes wrong, check the [FAQ](https://lshw54.github.io/maplelink/faq) first.

> If you open GamaPass or the built-in browser popup, `%LOCALAPPDATA%\com.maplelink.app\EBWebView` stores WebView2's cache — this is normal. Enable "GamaPass Incognito Mode" in settings or use the one-click reset option if you don't want login sessions retained.

## Tech Stack

| Layer | Tech |
|-------|------|
| UI Framework | [GPUI 0.3](https://www.gpui.rs/) (DirectX 11 GPU-accelerated native rendering) |
| Language & Runtime | [Rust](https://www.rust-lang.org/) + [Tokio](https://tokio.rs/) |
| Networking & Crypto | `reqwest` + `native-tls` (Schannel), Windows DPAPI, `aes-gcm`, `argon2`, `minisign-verify` |
| Web Popups (on-demand) | Native Win32 + `webview2-com` (zero Tauri, zero startup load) |
| Locale Emulation | **MapleLE** (`crates/maplelink-le` + `retour`, derived from [rslocalehook](https://github.com/HikariCalyx/rslocalehook)) |
| OS Integration | `windows-sys` / `windows-core`, `tray-icon`, `rfd`, `winreg` |

<details>
<summary>Architecture</summary>

The entire application ships as a single native Rust executable: GPUI handles GPU-accelerated UI rendering and input, while layered Rust modules own all business logic and side effects with zero cross-process IPC.

### Design Principles

1. **Single pure-Rust binary** — UI, business logic, auth, DLL injection, and client downloads are all written in Rust with zero WebView2 on startup and no Node.js / frontend toolchain.
2. **Layered architecture** — `ui/` → `commands/` → `core/` → `services/` → `models/`, following Clean Architecture.
3. **INI config round-trip guarantee** — serialize then parse back = identical values (verified by property tests).
4. **Sessions never touch disk** — session tokens live in memory only and are cleared on exit/logout. Saved passwords are DPAPI-encrypted, readable only by the same Windows account.
5. **Embedded locale hook & locales** — **MapleLE** (`maple_le.dll`) and locale dictionaries are gzip-compressed and embedded at compile time via `build.rs`, with no external files to download.

### High-Level Architecture

```mermaid
graph TB
    subgraph UI ["Native UI Layer (Rust / GPUI 0.3 + DirectX 11)"]
        Views[Views: Login / Launcher / Toolbox / ClientManager / DebugConsole]
        State[GPUI Entities & State]
        Tray[Win32 System Tray]
    end

    subgraph Runtime ["Core & Runtime (Rust / Tokio)"]
        AppRT[AppRuntime & Event Broadcast]
        Commands[commands/]
        Core[core/]
        Services[services/]
        Models[models/]
    end

    subgraph External ["External & OS"]
        Beanfun[Beanfun API]
        FS[File System / DPAPI]
        Process[OS Processes / MapleLE]
        WebView[On-demand Win32 WebView2 Popups]
        Updater[GitHub Releases]
    end

    Views --> State
    Views --> Commands
    Tray --> AppRT
    AppRT -.->|broadcast AppEvent| Views
    Commands --> Core
    Commands --> Services
    Core --> Models
    Services --> Models
    Services --> Beanfun
    Services --> FS
    Services --> Process
    Services --> WebView
    Services --> Updater
```

### Request Flow

```mermaid
sequenceDiagram
    participant UI as GPUI View
    participant RT as AppRuntime (Tokio)
    participant CMD as commands/
    participant CORE as core/
    participant SVC as services/
    participant EXT as External

    UI->>RT: spawn async command
    RT->>CMD: commands::auth::login(state, req)
    CMD->>CORE: core::auth::validate_input(...)
    CMD->>SVC: beanfun_service::login(...)
    SVC->>EXT: HTTPS POST to Beanfun
    EXT-->>SVC: Response
    SVC-->>CMD: Result<Session, Error>
    CMD-->>RT: Ok(SessionInfo) | Err(ErrorDto)
    RT-->>UI: Update GPUI Entity state & re-render
```

### Project Structure

```
Cargo.toml                     # App manifest (GPUI + Tokio + size-optimized release profile)
build.rs                       # Builds & embeds MapleLE (maple_le.dll.gz), gzips locales, embeds icon.ico
src/
├── main.rs                    # Entry point (Windows GUI subsystem)
├── lib.rs                     # Startup flow, subprocess modes, elevation, background tasks
├── runtime.rs                 # Tokio runtime, AppDirs, global AppEvent broadcast
├── i18n.rs                    # Embedded gzipped locale dictionaries & error localization
├── ui/                        # Pure native GPUI UI layer
│   ├── app.rs                 # Main window root entity, pages, and animations
│   ├── login_view.rs          # Login page (normal, QR, TOTP, GamaPass, verify)
│   ├── launcher_view.rs       # Main page (account grid, OTP, launch, Classic)
│   ├── toolbox_view.rs        # Toolbox (settings, account manager, environment, about)
│   ├── client_manager_view.rs # Dedicated client download / update / verify window
│   ├── debug_console_view.rs  # Dedicated real-time debug console window
│   ├── modals.rs              # Modal dialogs & confirmations
│   ├── widgets.rs / theme.rs  # Shared UI widgets, dark/light themes, animations
│   ├── assets.rs / icons.rs   # Embedded raster & SVG vector assets
│   └── tray.rs / win32_window.rs # System tray & Win32 borderless DWM integration
├── commands/                  # Command layer (auth, account, launcher, client, config, browser, passkey, update, system)
├── core/                      # Pure business logic (auth, config_parser, game_launcher, game_intercept, error)
├── services/                  # Side effects (Beanfun API, DPAPI storage, MapleLE injection, native WebView2, client downloads, updater, local proxy)
├── models/                    # Domain structs and state models (incl. multi-session support)
└── utils/                     # Helpers (DPAPI, DES, clipboard, ASCII short paths)

crates/
└── maplelink-le/              # MapleLE standalone cdylib: injected locale / timezone / IME emulation DLL (LGPL-3.0)

locales/                       # en-US / zh-TW / zh-CN translations
icons/                         # App & game icon assets
tests/                         # Integration tests
```

### Pages & Window Sizes

| Window / Page | Standard Size (logical) | Compact Mode | Description |
|---------------|-------------------------|--------------|-------------|
| Login | 350 × 600 | 350 × 502 | Login forms (auto-adjusts for banners & modes) |
| Main | 760 × 530 | 340 × 352 | Account grid, OTP, launch button |
| Toolbox | 780 × 520 | 620 × 450 | Tools, settings, account manager, about |
| Client Manager | 980 × 680 | Resizable | Game client download, updates, and file verification |
| Debug Console | 1000 × 520 | Resizable | Real-time logs, search, and sensitive data masking |

</details>

## Development

**Prerequisites:** Windows 10/11 + Rust stable (`x86_64-pc-windows-msvc`) and Visual Studio Build Tools (no Node.js required). The repo uses `rust-lld` out of the box via `.cargo/config.toml`.

```bash
cargo run                  # run in development mode
cargo build --release      # production build (outputs target/release/maplelink.exe)
```

### Code Standards & Testing

```bash
cargo fmt --all --check                    # format check
cargo clippy --all-targets -- -D warnings  # lint
cargo test --no-fail-fast                  # unit + property + integration tests

# Git commits follow Conventional Commits
# feat: / fix: / refactor: / perf: / chore: / docs: ...
```

## Contact

- Bug reports and feature requests: [GitHub Issues](../../issues)
- Discord: [https://discord.gg/uUn9aAm9ww](https://discord.gg/uUn9aAm9ww)
- QQ: `2157875454`

## Contributing

Fork → branch → test → PR.

## Credits

- Inspired by [pungin/Beanfun](https://github.com/pungin/Beanfun).
- **MapleLE** (`crates/maplelink-le`) is derived from [HikariCalyx/rslocalehook](https://github.com/HikariCalyx/rslocalehook) (LGPL-3.0) with MapleLink's Big5 and IME fixes.

## License

MapleLink is licensed under MIT; the embedded `crates/maplelink-le` locale hook DLL is licensed under LGPL-3.0-only.
