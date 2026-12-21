<p align="center">
  <img src="icons/128x128.png" width="80" />
</p>

<h1 align="center">MapleLink</h1>

<p align="center">純原生 Rust + GPUI 新世代 Beanfun 第三方啟動器</p>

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
  <a href="https://lshw54.github.io/maplelink/">官方網站</a> · <a href="https://lshw54.github.io/maplelink/download">下載</a> · <a href="https://lshw54.github.io/maplelink/guide">新手教學</a> · <a href="https://lshw54.github.io/maplelink/faq">常見問題</a> · <a href="#功能特色">功能</a> · <a href="#開發指南">開發</a> · <a href="README.en.md">English</a>
</p>

---

⚠️ **本程式並非遊戲橘子官方產品。** 使用前請自行評估風險，並確認下載來源是否安全。

📖 下載、新手教學與常見問題都在 **[官方網站](https://lshw54.github.io/maplelink/)**。

> **📢 雙線並行開發公告 (Project Status)**
>
> 本專案目前與原版 **[Beanfun](https://github.com/pungin/Beanfun)** 維持**雙線並行開發**，旨在為玩家提供更具彈性的選擇。雙方專案各有其明確的定位：
> - **MapleLink (本專案)**：專為純《新楓之谷》玩家打造。採用純原生 Rust + GPUI 架構，作為**新技術實驗**與**快速排查登入異常問題**的先行區。
> - **Beanfun**：以支援**所有橘子旗下遊戲**為目標，持續優化並提供高相容性的全生態服務。
>
> 詳情請參閱：[關於 Beanfun 與 MapleLink 雙線並行開發的說明 (pungin/Beanfun#323)](https://github.com/pungin/Beanfun/issues/323)

## 為什麼要做 MapleLink？

原版 [Beanfun 啟動器](https://github.com/pungin/Beanfun) 使用多年，但底層架構已經老舊（.NET WinForms），不易維護也難以擴充。MapleLink 從零重寫並進一步進化為**全原生 Rust 桌面應用**：

- **100% 純 Rust + GPUI 原生介面** — 採用 Zed 的 [GPUI](https://www.gpui.rs/)（DirectX 11 GPU 加速渲染），告別 Tauri、React 與瀏覽器殼層；啟動不載入 WebView2，單一可攜執行檔（約 10.4 MB）、記憶體佔用極低、秒開流暢。
- **所有邏輯與 UI 單一架構** — Session 管理、OTP、帳號解析、區域模擬 DLL 注入、客戶端下載校驗、程序控制全部直跑原生 Rust，無跨語言 IPC 序列化負擔。
- **按需 WebView2 彈窗** — 日常登入與啟動零 WebView2；僅在 GamaPass、reCAPTCHA、儲值中心或內建 Beanfun 瀏覽器等網頁流程時，才以原生 Win32 COM 按需建立彈窗。
- **Clean Architecture** — `ui/` (GPUI) → `commands/` → `core/` → `services/` → `models/`，清楚分層、易於測試與維護。
- **設定與帳號安全分離** — 設定寫在 `config.ini`，已儲存的帳號密碼以 Windows DPAPI 加密存於 `accounts.dat`，並支援 Argon2id + AES-256-GCM 加密備份匯出／匯入，HK / TW 通用。

## 功能特色

| 分類 | 功能 | 說明 |
|------|------|------|
| 🔐 登入 | 帳號密碼登入 | 支援記住密碼，依地區分別儲存 |
| | TOTP 驗證 | HK 地區雙重驗證 |
| | QR Code 登入 | TW 地區掃碼登入 |
| | GamaPass 登入 | TW 地區 GamaPass 驗證，支援密碼管理器擴充與無痕模式 |
| | 進階驗證 | 圖形驗證碼自動處理 |
| 🍁 懷舊服 | 經典版登入 | 以 HK 帳密或 TW GamaPass 登入《新楓之谷：經典版》 |
| | 一鍵啟動 | 自動完成 SSO 並透過 Nexon Game Manager 直接開遊戲（無需手動確認） |
| | 環境自檢 | 偵測 NGM 是否安裝，缺少時提供下載或手動指定路徑 |
| 👥 帳號 | 多帳號管理 | 帳號列表、右鍵選單、拖曳排序、自訂名稱 |
| | 多 Session 登入 | 同一視窗內同時登入多個帳號，支援跨地區 |
| | 免登入啟動 | 登入頁面直接啟動遊戲，無需先登入帳號 |
| 🎮 啟動 | OTP 一鍵取得 | 取得後自動複製或貼入遊戲視窗 |
| | 原生區域模擬 | 內嵌 **MapleLE**（`maple_le.dll`）自動注入，支援繁中語系、IME 輸入法修正與反外掛排除 |
| | 阻止自動更新 | 可選擇自動關閉 Patcher.exe |
| 📦 客戶端 | 遊戲客戶端管理 | 獨立 GPUI 視窗，支援官方客戶端下載、差異更新、斷點續傳與 SHA-256 校驗 |
| 🌐 網頁 | Beanfun 瀏覽器 | 原生 Win32 WebView2 彈窗，內建網址列、前進後退與常用連結，登入一次直達官網與活動頁 |
| 🌍 地區 | HK + TW | 完整支援兩個地區 |
| 🎨 介面 | 主題與佈局 | 深色 / 淺色 / 跟隨系統、標準 / 緊湊模式、系統匣常駐、軟體渲染相容模式 |
| | 多語言 | English、繁體中文、简体中文（內嵌編譯，零磁碟讀取） |
| | DPI 適配 | 原生 PerMonitorV2 DPI 支援，高分屏清晰銳利 |
| 🔄 更新 | 自動更新 | 透過 GitHub Releases + Minisign 簽章驗證，自動偵測代理並 fallback |
| | 下載進度 | 顯示速度、百分比，支援背景下載與稍後重啟 |
| 🛠 工具 | 除錯主控台 | 獨立 GPUI 視窗，即時 log、敏感資料自動遮蔽、篩選 / 搜尋 / 複製 |
| | 加速器相容 | 支援 UU 等遊戲加速器，內建本機代理與 SSL 容錯 |

## 使用方式

**系統需求：** Windows 10 / 11（64-bit）
> 主程式介面為原生 GPUI（DirectX 11，並支援軟體渲染回退），**一般帳密 / QR / TOTP 登入與啟動無需 WebView2**。僅使用 GamaPass、reCAPTCHA 或內建 Beanfun 瀏覽器等網頁彈窗時，需要 [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)（Windows 11 已內建）。

1. 前往[下載頁](https://lshw54.github.io/maplelink/download)取得最新版本，或直接到 [GitHub Releases](../../releases/latest)
2. 解壓後直接執行 `maplelink.exe`，無需安裝

第一次使用建議跟著[新手教學](https://lshw54.github.io/maplelink/guide)走一遍，遇到問題先看[常見問題](https://lshw54.github.io/maplelink/faq)。

> 若曾開啟 GamaPass 或內建瀏覽器彈窗，`%LOCALAPPDATA%\com.maplelink.app\EBWebView` 會建立 WebView2 快取，屬於正常現象。若不想保留 GamaPass 登入狀態，可在設定中開啟「GamaPass 無痕模式」或一鍵清除快取。

## 技術棧

| 層級 | 技術 |
|------|------|
| UI 框架 | [GPUI 0.3](https://www.gpui.rs/)（DirectX 11 GPU 加速原生渲染） |
| 語言與執行環境 | [Rust](https://www.rust-lang.org/) + [Tokio](https://tokio.rs/) |
| 網路與安全 | `reqwest` + `native-tls`（Schannel）、Windows DPAPI、`aes-gcm`、`argon2`、`minisign-verify` |
| 網頁彈窗（按需） | 原生 Win32 + `webview2-com`（零 Tauri / 零啟動載入） |
| 區域模擬 | **MapleLE**（`crates/maplelink-le` + `retour`，基於 [rslocalehook](https://github.com/HikariCalyx/rslocalehook) 改進） |
| 系統整合 | `windows-sys` / `windows-core`、`tray-icon`、`rfd`、`winreg` |

<details>
<summary>架構設計</summary>

整個應用程式為單一純 Rust 執行檔：GPUI 負責原生 GPU 介面渲染與互動，業務邏輯與副作用統一由分層模組管理，無需前／後端跨程序 IPC。

### 設計原則

1. **純原生單一執行檔** — UI、業務邏輯、驗證、DLL 注入與客戶端下載全數以 Rust 撰寫，啟動零 WebView2、無 Node.js / Web 打包依賴
2. **分層架構** — `ui/` → `commands/` → `core/` → `services/` → `models/`，依照 Clean Architecture 劃分職責
3. **設定檔讀寫一致** — INI 設定檔序列化後再解析保證完全等價（附 property tests 驗證）
4. **Session 不落地** — Session token 只存在記憶體中，登出或關閉程式立即清除；已儲存密碼經 DPAPI 加密，僅同一 Windows 帳戶可解開
5. **區域模擬與語系隨程式內嵌** — **MapleLE**（`maple_le.dll`）與多語言字典皆於 `build.rs` 編譯期 gzip 壓縮內嵌，不依賴外部檔案

### 整體架構圖

```mermaid
graph TB
    subgraph UI ["原生 UI 層（Rust / GPUI 0.3 + DirectX 11）"]
        Views[Views: Login / Launcher / Toolbox / ClientManager / DebugConsole]
        State[GPUI Entities & State]
        Tray[Win32 System Tray]
    end

    subgraph Runtime ["核心與執行期（Rust / Tokio）"]
        AppRT[AppRuntime & Event Broadcast]
        Commands[commands/ 指令層]
        Core[core/ 純業務邏輯]
        Services[services/ 服務與副作用層]
        Models[models/ 資料模型]
    end

    subgraph External ["外部與系統介面"]
        Beanfun[Beanfun API]
        FS[檔案系統 / DPAPI]
        Process[OS 程序 / MapleLE]
        WebView[按需 Win32 WebView2 彈窗]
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

### 請求流程

```mermaid
sequenceDiagram
    participant UI as GPUI View
    participant RT as AppRuntime (Tokio)
    participant CMD as commands/
    participant CORE as core/
    participant SVC as services/
    participant EXT as 外部服務

    UI->>RT: spawn async command
    RT->>CMD: commands::auth::login(state, req)
    CMD->>CORE: core::auth::validate_input(...)
    CMD->>SVC: beanfun_service::login(...)
    SVC->>EXT: HTTPS POST 至 Beanfun
    EXT-->>SVC: 回應
    SVC-->>CMD: Result<Session, Error>
    CMD-->>RT: Ok(SessionInfo) | Err(ErrorDto)
    RT-->>UI: 更新 GPUI Entity 狀態並重繪
```

### 專案結構

```
Cargo.toml                     # 主程式設定（GPUI + Tokio + release 體積優化）
build.rs                       # 編譯內嵌 MapleLE (maple_le.dll.gz)、壓縮 locales、嵌入 icon.ico
src/
├── main.rs                    # 進入點（Windows GUI subsystem）
├── lib.rs                     # 啟動流程、子程序模式、自動提權與背景工作
├── runtime.rs                 # Tokio 執行期、AppDirs、全域 AppEvent 廣播
├── i18n.rs                    # 內嵌 gzip 多語言載入與錯誤訊息本地化
├── ui/                        # 純原生 GPUI 介面層
│   ├── app.rs                 # 主視窗根元件、分頁與動畫狀態
│   ├── login_view.rs          # 登入頁（帳密、QR、TOTP、GamaPass、驗證）
│   ├── launcher_view.rs       # 主頁（帳號列表、OTP、一鍵啟動、懷舊服）
│   ├── toolbox_view.rs        # 工具箱（設定、帳號管理、環境檢查、關於）
│   ├── client_manager_view.rs # 獨立客戶端下載／更新／校驗視窗
│   ├── debug_console_view.rs  # 獨立即時除錯主控台視窗
│   ├── modals.rs              # 對話框與確認視窗
│   ├── widgets.rs / theme.rs  # 共用元件、深淺主題與動畫
│   ├── assets.rs / icons.rs   # 內嵌圖示與 SVG 向量資產
│   └── tray.rs / win32_window.rs # 系統匣與 Win32 無邊框 DWM 整合
├── commands/                  # 指令層（auth、account、launcher、client、config、browser、passkey、update、system）
├── core/                      # 純業務邏輯（auth、config_parser、game_launcher、game_intercept、error）
├── services/                  # 副作用封裝（Beanfun API、DPAPI 儲存、MapleLE 注入、native WebView2、客戶端下載、自動更新、本機代理）
├── models/                    # 領域結構與狀態模型（含多 session 支援）
└── utils/                     # 工具函式（DPAPI、DES、剪貼簿、ASCII 短路徑等）

crates/
└── maplelink-le/              # MapleLE 獨立 cdylib：注入遊戲程序的語系／時區／IME 模擬 DLL（LGPL-3.0）

locales/                       # en-US / zh-TW / zh-CN 翻譯字典
icons/                         # 應用程式與遊戲圖示資產
tests/                         # 整合測試
```

### 頁面與視窗尺寸

| 視窗 / 頁面 | 標準尺寸（邏輯像素） | 緊湊模式 | 說明 |
|-------------|---------------------|----------|------|
| Login | 350 × 600 | 350 × 502 | 登入表單（視公告／更新列與模式自動調整） |
| Main | 760 × 530 | 340 × 352 | 帳號列表、OTP、啟動按鈕 |
| Toolbox | 780 × 520 | 620 × 450 | 工具、設定、帳號管理、關於 |
| Client Manager | 980 × 680 | 可縮放 | 遊戲客戶端下載、更新與檔案校驗 |
| Debug Console | 1000 × 520 | 可縮放 | 即時日誌檢視、搜尋與敏感資料遮蔽 |

</details>

## 開發指南

**環境需求：** Windows 10/11 + Rust stable（`x86_64-pc-windows-msvc`）與 Visual Studio Build Tools（不需 Node.js）。專案已透過 `.cargo/config.toml` 自動使用工具鏈內建的 `rust-lld`。

```bash
cargo run                  # 開發模式啟動
cargo build --release      # 正式建置（輸出 target/release/maplelink.exe）
```

### 程式碼規範與測試

```bash
cargo fmt --all --check                    # 格式檢查
cargo clippy --all-targets -- -D warnings  # 靜態分析
cargo test --no-fail-fast                  # 單元測試 + 屬性測試 + 整合測試

# Git commit 遵循 Conventional Commits
# feat: / fix: / refactor: / perf: / chore: / docs: ...
```

## 交流與回報

- 問題回報、功能建議：[GitHub Issues](../../issues)
- Discord：[https://discord.gg/uUn9aAm9ww](https://discord.gg/uUn9aAm9ww)
- QQ：`2157875454`

## 貢獻方式

Fork → 建立分支 → 測試 → 發送 PR。

## 致謝

- 靈感來自 [pungin/Beanfun](https://github.com/pungin/Beanfun)。
- **MapleLE**（`crates/maplelink-le`）基於 [HikariCalyx/rslocalehook](https://github.com/HikariCalyx/rslocalehook)（LGPL-3.0）改進並加入 Big5 / IME 修正。

## 授權條款

MapleLink 主程式採用 MIT 授權；內嵌的 `crates/maplelink-le` 區域模擬 DLL 遵循 LGPL-3.0-only 授權。
