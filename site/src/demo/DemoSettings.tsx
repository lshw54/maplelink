import React, { useEffect, useRef, useState, type CSSProperties } from "react";
import clsx from "clsx";
import { useT } from "./i18n";
import { NATIVE_INPUT } from "./native";
import UiFrame from "./UiFrame";
import UiCoach from "./UiCoach";
import UiToolbox, { type ToolboxTabKey } from "./UiToolbox";
import styles from "./DemoSettings.module.css";

type SettingsCategory = "all" | "appearance" | "game" | "launch" | "network" | "privacy";

interface AccentPreset {
  id: string;
  hex: string;
  rgb: string;
  dark: string;
  deep: string;
  label: (t: ReturnType<typeof useT>) => string;
}

const ACCENT_PRESETS: AccentPreset[] = [
  {
    id: "maple",
    hex: "#e8a23a",
    rgb: "232, 162, 58",
    dark: "#c47a1a",
    deep: "#c46a00",
    label: (t) => t("楓葉橙（預設）", "枫叶橙（默认）", "Maple orange (default)"),
  },
  {
    id: "blue",
    hex: "#3b82f6",
    rgb: "59, 130, 246",
    dark: "#326fd1",
    deep: "#2c62b9",
    label: (t) => t("藍", "蓝", "Blue"),
  },
  {
    id: "teal",
    hex: "#14b8a6",
    rgb: "20, 184, 166",
    dark: "#119c8d",
    deep: "#0f8a7d",
    label: (t) => t("青", "青", "Teal"),
  },
  {
    id: "green",
    hex: "#22c55e",
    rgb: "34, 197, 94",
    dark: "#1da750",
    deep: "#1a9447",
    label: (t) => t("綠", "绿", "Green"),
  },
  {
    id: "purple",
    hex: "#a855f7",
    rgb: "168, 85, 247",
    dark: "#8f48d2",
    deep: "#7e40b9",
    label: (t) => t("紫", "紫", "Purple"),
  },
  {
    id: "pink",
    hex: "#ec4899",
    rgb: "236, 72, 153",
    dark: "#c93d82",
    deep: "#b13673",
    label: (t) => t("粉紅", "粉红", "Pink"),
  },
  {
    id: "red",
    hex: "#ef4444",
    rgb: "239, 68, 68",
    dark: "#cb3a3a",
    deep: "#b33333",
    label: (t) => t("紅", "红", "Red"),
  },
];

function matchesQuery(q: string, ...fields: (string | undefined)[]) {
  if (!q) return true;
  return fields.some((f) => f && f.toLowerCase().includes(q));
}

function FolderIcon({ accent }: { accent?: boolean }) {
  return (
    <svg
      viewBox="0 0 24 24"
      width="12.5"
      height="12.5"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={clsx(styles.pathIcon, accent && styles["pathIcon--accent"])}
      aria-hidden="true"
    >
      <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" />
    </svg>
  );
}

function SparklesIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      width="11.5"
      height="11.5"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8L12 3z" />
      <path d="M19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8L19 16z" />
    </svg>
  );
}

/**
 * Native GPUI Unified Settings Hub (sticky header + live search + 6 category
 * filter pills + two-tier path cards + double-ring accent swatches + badges).
 * `focus` selects which category opens first and which control the coach nudges.
 */
export default function DemoSettings({ focus = "path" }: { focus?: "path" | "patcher" }) {
  const t = useT();
  const [tab, setTab] = useState<ToolboxTabKey>("settings");
  const [category, setCategory] = useState<SettingsCategory>(focus === "patcher" ? "launch" : "game");
  const [search, setSearch] = useState("");

  // Appearance state
  const [theme, setTheme] = useState<"system" | "dark" | "light">("dark");
  const [langChoice, setLangChoice] = useState<"en-US" | "zh-TW" | "zh-CN">("zh-TW");
  const [accentId, setAccentId] = useState("maple");
  const [compactUi, setCompactUi] = useState(false);
  const [disableHwAccel, setDisableHwAccel] = useState(false);

  // Game & Paths state
  const [gamePath, setGamePath] = useState<string | null>(null);
  const [detecting, setDetecting] = useState(false);
  const [lrFallback, setLrFallback] = useState<string | null>(null);
  const [ngmPath, setNgmPath] = useState<string | null>(null);
  const [enterAction, setEnterAction] = useState<"ask" | "copy" | "otp">("ask");

  // Launch & Login state
  const [skipPlay, setSkipPlay] = useState(true);
  const [autoLaunch, setAutoLaunch] = useState(false);
  const [killPatcher, setKillPatcher] = useState(false);
  const [traditionalLogin, setTraditionalLogin] = useState(true);
  const [defaultLogin, setDefaultLogin] = useState<"normal" | "qr">("normal");

  // Network & Updates state
  const [autoUpdate, setAutoUpdate] = useState(true);
  const [updateChannel, setUpdateChannel] = useState<"release" | "pre-release">("release");
  const [githubHosts, setGithubHosts] = useState(true);
  const [webviewProxy, setWebviewProxy] = useState(false);

  // Privacy & Advanced state
  const [closeBehavior, setCloseBehavior] = useState<"ask" | "quit" | "tray">("ask");
  const [hideAccounts, setHideAccounts] = useState(false);
  const [incognito, setIncognito] = useState(false);
  const [debugConsole, setDebugConsole] = useState(false);

  const [toast, setToast] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const toastTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const detectTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(
    () => () => {
      if (toastTimer.current) clearTimeout(toastTimer.current);
      if (detectTimer.current) clearTimeout(detectTimer.current);
    },
    [],
  );

  function showToast(msg: string) {
    setToast(msg);
    if (toastTimer.current) clearTimeout(toastTimer.current);
    toastTimer.current = setTimeout(() => setToast(null), 2200);
  }

  function autoDetectPath() {
    if (detecting) return;
    setDetecting(true);
    detectTimer.current = setTimeout(() => {
      setDetecting(false);
      setGamePath("C:\\Games\\MapleStory\\MapleStory.exe");
      showToast(t("已自動偵測到 MapleStory.exe", "已自动检测到 MapleStory.exe", "MapleStory.exe detected"));
      if (focus === "path") setDone(true);
    }, 550);
  }

  function browsePath() {
    setGamePath("C:\\Games\\MapleStory\\MapleStory.exe");
    if (focus === "path") setDone(true);
  }

  function togglePatcher() {
    const next = !killPatcher;
    setKillPatcher(next);
    if (focus === "patcher") setDone(true);
  }

  function toggleHwAccel() {
    setDisableHwAccel((v) => !v);
    showToast(
      t(
        "設定已儲存，重新啟動 MapleLink 後生效",
        "设置已保存，重新启动 MapleLink 后生效",
        "Saved — restart MapleLink for this change to take effect",
      ),
    );
  }

  function reset() {
    setDone(false);
    setGamePath(null);
    setLrFallback(null);
    setNgmPath(null);
    setKillPatcher(false);
    setSearch("");
    setTab("settings");
    setCategory(focus === "patcher" ? "launch" : "game");
    setTheme("dark");
    setAccentId("maple");
    setToast(null);
  }

  const activePreset = ACCENT_PRESETS.find((p) => p.id === accentId) ?? ACCENT_PRESETS[0];
  const windowStyle: CSSProperties = {
    ["--ml-accent" as string]: activePreset.hex,
    ["--ml-accent-rgb" as string]: activePreset.rgb,
    ["--ml-accent-dark" as string]: activePreset.dark,
    ["--ml-accent-deep" as string]: activePreset.deep,
  };

  const query = search.trim().toLowerCase();
  const hasQuery = query.length > 0;
  const showCat = (cat: SettingsCategory) => hasQuery || category === "all" || category === cat;

  const categories: { key: SettingsCategory; label: string }[] = [
    { key: "all", label: t("全部", "全部", "All") },
    { key: "appearance", label: t("外觀", "外观", "Appearance") },
    { key: "game", label: t("遊戲與路徑", "游戏与路径", "Game & Paths") },
    { key: "launch", label: t("啟動與登入", "启动与登录", "Launch & Login") },
    { key: "network", label: t("連線與更新", "连接与更新", "Network & Updates") },
    { key: "privacy", label: t("隱私與進階", "隐私与高级", "Privacy & Advanced") },
  ];

  // Build visible sections dynamically so live search & empty state match GPUI 1:1
  const sections: React.ReactNode[] = [];

  // 1. Appearance
  if (showCat("appearance")) {
    const secTitle = t("外觀", "外观", "Appearance");
    const rows: React.ReactNode[] = [];

    const themeLbl = t("主題", "主题", "Theme");
    if (matchesQuery(query, secTitle, themeLbl, "theme dark light system 主題 深色 淺色 系統 主题 浅色")) {
      rows.push(
        <div key="theme" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{themeLbl}</div>
          </div>
          <div className={styles.seg}>
            {(
              [
                ["system", t("系統", "系统", "System")],
                ["dark", t("深色", "深色", "Dark")],
                ["light", t("淺色", "浅色", "Light")],
              ] as const
            ).map(([val, lbl]) => (
              <button
                key={val}
                type="button"
                className={clsx(styles.segItem, theme === val && styles["segItem--on"])}
                onClick={() => setTheme(val)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>,
      );
    }

    const langLbl = t("語言", "语言", "Language");
    if (matchesQuery(query, secTitle, langLbl, "language english zh-tw zh-cn 語言 繁體 簡體 语言 简体")) {
      rows.push(
        <div key="lang" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{langLbl}</div>
          </div>
          <div className={styles.seg}>
            {(
              [
                ["en-US", "English"],
                ["zh-TW", "繁體中文"],
                ["zh-CN", "简体中文"],
              ] as const
            ).map(([val, lbl]) => (
              <button
                key={val}
                type="button"
                className={clsx(styles.segItem, langChoice === val && styles["segItem--on"])}
                onClick={() => setLangChoice(val)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>,
      );
    }

    const accLbl = t("主題色", "主题色", "Accent colour");
    if (matchesQuery(query, secTitle, accLbl, "accent color maple blue teal green purple pink red 主題色 顏色 色票 楓葉橙 主题色 颜色")) {
      rows.push(
        <div key="accent" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{accLbl}</div>
          </div>
          <div className={styles.accentWrap}>
            <span className={styles.accentName}>{activePreset.label(t)}</span>
            <div className={styles.swatches}>
              {ACCENT_PRESETS.map((preset) => {
                const active = preset.id === accentId;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    title={preset.label(t)}
                    aria-label={preset.label(t)}
                    className={clsx(styles.swatchRing, active && styles["swatchRing--on"])}
                    style={{ borderColor: active ? preset.hex : "transparent" }}
                    onClick={() => setAccentId(preset.id)}
                  >
                    <span className={styles.swatchDot} style={{ background: preset.hex }}>
                      {active && (
                        <svg
                          viewBox="0 0 16 16"
                          width="10.5"
                          height="10.5"
                          fill="none"
                          stroke="#ffffff"
                          strokeWidth="2.2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden="true"
                        >
                          <path d="M3 8.5l3.2 3.2L13 4.5" />
                        </svg>
                      )}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        </div>,
      );
    }

    const compactLbl = t("精簡啟動器", "精简启动器", "Compact launcher");
    const compactDesc = t(
      "把啟動器縮成小巧的單欄視窗，只保留帳號、OTP 與開始遊戲，方便放在遊戲旁邊。",
      "把启动器缩成小巧的单栏窗口，只保留账号、OTP 与开始游戏，方便放在游戏旁边。",
      "Shrink the launcher to a small single-column window — accounts, OTP and Play only.",
    );
    if (matchesQuery(query, secTitle, compactLbl, compactDesc, "compact ui mini window launcher 精簡 精简 小巧 單欄")) {
      rows.push(
        <div key="compact" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{compactLbl}</div>
            <div className={styles.rowDesc}>{compactDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={compactUi}
            className={clsx(styles.toggle, compactUi && styles["toggle--on"])}
            onClick={() => setCompactUi((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    const hwLbl = t("關閉硬體加速", "关闭硬件加速", "Disable hardware acceleration");
    const hwDesc = t(
      "改用 CPU 軟體渲染介面與內嵌網頁，不佔用顯示卡資源，可減少與遊戲搶佔 GPU 或畫面卡頓的情況。需重新啟動 MapleLink 後生效。",
      "改用 CPU 软件渲染界面与内嵌网页，不占用显卡资源，可减少与游戏抢占 GPU 或画面卡顿的情况。需重新启动 MapleLink 后生效。",
      "Use CPU software rendering for the launcher UI and embedded webviews so MapleLink uses zero GPU/VRAM and avoids competing with the game. Restart MapleLink to apply.",
    );
    if (matchesQuery(query, secTitle, hwLbl, hwDesc, "gpu cpu hardware acceleration software render warp 硬體加速 硬件加速 重啟 重启 卡頓")) {
      rows.push(
        <div key="hw" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitleRow}>
              <span className={styles.rowTitle}>{hwLbl}</span>
              <span className={clsx(styles.pill, styles["pill--warn"])}>
                {t("需重啟", "需重启", "Restart required")}
              </span>
            </div>
            <div className={styles.rowDesc}>{hwDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={disableHwAccel}
            className={clsx(styles.toggle, disableHwAccel && styles["toggle--on"])}
            onClick={toggleHwAccel}
          >
            <i />
          </button>
        </div>,
      );
    }

    if (rows.length > 0) {
      sections.push(
        <section key="sec-appearance" className={styles.sec}>
          <h3>{secTitle}</h3>
          <div className={styles.card}>{rows}</div>
        </section>,
      );
    }
  }

  // 2. Game & Paths
  if (showCat("game")) {
    const secTitle = t("遊戲", "游戏", "Game");
    const rows: React.ReactNode[] = [];

    const gpLbl = t("遊戲路徑", "游戏路径", "Game Path");
    const gpDesc = t(
      "先搜尋 MapleLink 所在資料夾，再查詢 Windows 登錄檔。",
      "先搜索 MapleLink 所在文件夹，再检查 Windows 注册表。",
      "Looks next to MapleLink first, then checks the Windows registry.",
    );
    if (matchesQuery(query, secTitle, gpLbl, gpDesc, "game path maplestory exe browse detect reset 遊戲路徑 游戏路径 自動偵測 瀏覽 重設")) {
      const custom = Boolean(gamePath);
      rows.push(
        <div key="game-path" className={styles.pathRow}>
          <div className={styles.pathTop}>
            <div className={styles.rowTitleRow}>
              <span className={styles.rowTitle}>{gpLbl}</span>
              <span className={clsx(styles.pill, custom ? styles["pill--accent"] : styles["pill--muted"])}>
                {custom ? t("已自訂", "已自定义", "Custom") : t("自動偵測", "自动检测", "Auto")}
              </span>
            </div>
            <div className={styles.pathActions}>
              <button
                type="button"
                disabled={detecting}
                className={clsx(styles.accentBtn, focus === "path" && !done && "ml-hint")}
                onClick={autoDetectPath}
              >
                <SparklesIcon />
                <span>{detecting ? t("偵測中…", "检测中…", "Detecting…") : t("自動偵測", "自动检测", "Auto-detect")}</span>
              </button>
              <button type="button" className={styles.rowBtn} onClick={browsePath}>
                {t("瀏覽", "浏览", "Browse")}
              </button>
              {custom && (
                <button
                  type="button"
                  className={styles.rowBtn}
                  onClick={() => {
                    setGamePath(null);
                    if (focus === "path") setDone(false);
                  }}
                >
                  {t("重設", "重置", "Reset")}
                </button>
              )}
            </div>
          </div>
          <div className={styles.pathBar}>
            <FolderIcon accent={custom} />
            <span className={clsx(styles.pathText, custom && styles["pathText--custom"])}>
              {gamePath ?? t("自動偵測", "自动检测", "Auto-detect")}
            </span>
          </div>
          <div className={styles.rowDesc}>{gpDesc}</div>
        </div>,
      );
    }

    const lrLbl = t("語系轉換備用資料夾", "区域模拟备用文件夹", "Locale Remulator backup folder");
    const lrDesc = t(
      "請選擇純 ASCII 路徑。預設位置無法使用時，會將元件放在此處的 MapleLink\\lr 子資料夾。",
      "请选择纯 ASCII 路径。默认位置无法使用时，组件将存放在此处的 MapleLink\\lr 子文件夹。",
      "Choose an ASCII path. If the default folder is unavailable, LR files go under MapleLink\\lr here.",
    );
    if (matchesQuery(query, secTitle, lrLbl, lrDesc, "lr fallback dir locale remulator ascii 語系 備用資料夾 路径")) {
      const custom = Boolean(lrFallback);
      rows.push(
        <div key="lr-path" className={styles.pathRow}>
          <div className={styles.pathTop}>
            <div className={styles.rowTitleRow}>
              <span className={styles.rowTitle}>{lrLbl}</span>
              <span className={clsx(styles.pill, custom ? styles["pill--accent"] : styles["pill--muted"])}>
                {custom ? t("已自訂", "已自定义", "Custom") : t("自動偵測", "自动检测", "Auto")}
              </span>
            </div>
            <div className={styles.pathActions}>
              <button type="button" className={styles.rowBtn} onClick={() => setLrFallback("D:\\MapleLink")}>
                {t("瀏覽", "浏览", "Browse")}
              </button>
              {custom && (
                <button type="button" className={styles.rowBtn} onClick={() => setLrFallback(null)}>
                  {t("重設", "重置", "Reset")}
                </button>
              )}
            </div>
          </div>
          <div className={styles.pathBar}>
            <FolderIcon accent={custom} />
            <span className={clsx(styles.pathText, custom && styles["pathText--custom"])}>
              {lrFallback ?? t("自動選擇", "自动选择", "Automatic")}
            </span>
          </div>
          <div className={styles.rowDesc}>{lrDesc}</div>
        </div>,
      );
    }

    const ngmLbl = t("經典版 NGM 路徑", "经典版 NGM 路径", "Classic NGM path");
    const ngmDesc = t(
      "未自動偵測到 ngm:// 處理程式時使用，留空則自動偵測。",
      "未自动检测到 ngm:// 处理程序时使用，留空则自动检测。",
      "Used when the ngm:// handler isn't auto-detected; leave empty to auto-detect.",
    );
    if (matchesQuery(query, secTitle, ngmLbl, ngmDesc, "classic ngm nexon game manager path 經典版 懷舊服 经典版 路径")) {
      const custom = Boolean(ngmPath);
      rows.push(
        <div key="ngm-path" className={styles.pathRow}>
          <div className={styles.pathTop}>
            <div className={styles.rowTitleRow}>
              <span className={styles.rowTitle}>{ngmLbl}</span>
              <span className={clsx(styles.pill, custom ? styles["pill--accent"] : styles["pill--muted"])}>
                {custom ? t("已自訂", "已自定义", "Custom") : t("自動偵測", "自动检测", "Auto")}
              </span>
            </div>
            <div className={styles.pathActions}>
              <button
                type="button"
                className={styles.rowBtn}
                onClick={() => setNgmPath("C:\\ProgramData\\Nexon\\NGM\\NGM.exe")}
              >
                {t("瀏覽", "浏览", "Browse")}
              </button>
              {custom && (
                <button type="button" className={styles.rowBtn} onClick={() => setNgmPath(null)}>
                  {t("重設", "重置", "Reset")}
                </button>
              )}
            </div>
          </div>
          <div className={styles.pathBar}>
            <FolderIcon accent={custom} />
            <span className={clsx(styles.pathText, custom && styles["pathText--custom"])}>
              {ngmPath ?? t("自動偵測", "自动检测", "Auto-detect")}
            </span>
          </div>
          <div className={styles.rowDesc}>{ngmDesc}</div>
        </div>,
      );
    }

    const enterLbl = t("Enter 鍵", "Enter 键", "Enter key");
    const enterDesc = t(
      "選取遊戲帳號後按 Enter 要做的事。取得 OTP 時，若開啟「自動輸入」會一併輸入遊戲。",
      "选中游戏账号后按 Enter 要做的事。获取 OTP 时，若开启「自动输入」会一并输入游戏。",
      "What Enter does with a game account selected. Getting the OTP also types it into the game when auto-input is on.",
    );
    if (matchesQuery(query, secTitle, enterLbl, enterDesc, "enter key action ask copy otp 詢問 複製 帳號 取得")) {
      rows.push(
        <div key="enter-action" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{enterLbl}</div>
            <div className={styles.rowDesc}>{enterDesc}</div>
          </div>
          <div className={styles.seg}>
            {(
              [
                ["ask", t("詢問", "询问", "Ask")],
                ["copy", t("複製帳號", "复制账号", "Copy account")],
                ["otp", t("取得 OTP", "获取 OTP", "Get OTP")],
              ] as const
            ).map(([val, lbl]) => (
              <button
                key={val}
                type="button"
                className={clsx(styles.segItem, enterAction === val && styles["segItem--on"])}
                onClick={() => setEnterAction(val)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>,
      );
    }

    if (rows.length > 0) {
      sections.push(
        <section key="sec-game" className={styles.sec}>
          <h3>{secTitle}</h3>
          <div className={styles.card}>{rows}</div>
        </section>,
      );
    }
  }

  // 3. Launch & Login
  if (showCat("launch")) {
    const launchSec = t("啟動", "启动", "Launch");
    const rows: React.ReactNode[] = [];

    const skipLbl = t("跳過 Play 視窗", "跳过 Play 窗口", "Skip Play Window");
    if (matchesQuery(query, launchSec, skipLbl, "skip play confirm window 跳過 跳过 啟動 确认")) {
      rows.push(
        <div key="skip" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{skipLbl}</div>
          </div>
          <button
            type="button"
            aria-pressed={skipPlay}
            className={clsx(styles.toggle, skipPlay && styles["toggle--on"])}
            onClick={() => setSkipPlay((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    const alLbl = t("登入成功後自動啟動遊戲", "登录成功后自动启动游戏", "Auto-launch game after login");
    if (matchesQuery(query, launchSec, alLbl, "auto launch game after login 自動啟動 自动启动")) {
      rows.push(
        <div key="auto-launch" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{alLbl}</div>
          </div>
          <button
            type="button"
            aria-pressed={autoLaunch}
            className={clsx(styles.toggle, autoLaunch && styles["toggle--on"])}
            onClick={() => setAutoLaunch((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    const patcherLbl = t("阻止遊戲自動更新", "阻止游戏自动更新", "Block Game Auto-Update");
    const patcherDesc = t(
      "啟動遊戲時自動關閉 Patcher.exe，防止遊戲強制更新。",
      "启动游戏时自动关闭 Patcher.exe，防止游戏强制更新。",
      "Automatically kill Patcher.exe when launching the game to prevent forced updates.",
    );
    if (matchesQuery(query, launchSec, patcherLbl, patcherDesc, "auto kill patcher exe block update 阻止 自動更新")) {
      rows.push(
        <div key="patcher" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{patcherLbl}</div>
            <div className={styles.rowDesc}>{patcherDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={killPatcher}
            className={clsx(styles.toggle, killPatcher && styles["toggle--on"], focus === "patcher" && !done && "ml-hint")}
            onClick={togglePatcher}
          >
            <i />
          </button>
        </div>,
      );
    }

    const tradLbl = t("傳統模式登入", "传统模式登录", "Traditional Login Mode");
    const tradDesc = t(
      "啟動遊戲時不傳送伺服器連線參數。關閉此選項會將伺服器/連接埠/帳號/OTP 直接傳給遊戲。",
      "启动游戏时不传送服务器连接参数。关闭此选项会将服务器/端口/账号/OTP 直接传给游戏。",
      "Launch the game without passing server connection args. Disable this to pass server/port/account/OTP directly to the game.",
    );
    if (matchesQuery(query, launchSec, tradLbl, tradDesc, "traditional login args otp 傳統模式 传统模式 連線參數")) {
      rows.push(
        <div key="trad" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{tradLbl}</div>
            <div className={styles.rowDesc}>{tradDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={traditionalLogin}
            className={clsx(styles.toggle, traditionalLogin && styles["toggle--on"])}
            onClick={() => setTraditionalLogin((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    if (rows.length > 0) {
      sections.push(
        <section key="sec-launch" className={styles.sec}>
          <h3>{launchSec}</h3>
          <div className={styles.card}>{rows}</div>
        </section>,
      );
    }

    const loginSec = t("登入", "登录", "Login");
    const dlvLbl = t("預設登入方式", "默认登录方式", "Default Login Method");
    if (matchesQuery(query, loginSec, dlvLbl, "default login view normal qr code tw 預設登入 一般登入 台灣")) {
      sections.push(
        <section key="sec-login" className={styles.sec}>
          <h3>{loginSec}</h3>
          <div className={styles.card}>
            <div className={styles.row}>
              <div className={styles.rowInfo}>
                <div className={styles.rowTitle}>{dlvLbl}</div>
              </div>
              <div className={styles.seg}>
                {(
                  [
                    ["normal", t("一般登入", "一般登录", "Normal Login")],
                    ["qr", t("QR Code 登入", "QR Code 登录", "QR Code Login")],
                  ] as const
                ).map(([val, lbl]) => (
                  <button
                    key={val}
                    type="button"
                    className={clsx(styles.segItem, defaultLogin === val && styles["segItem--on"])}
                    onClick={() => setDefaultLogin(val)}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </section>,
      );
    }
  }

  // 4. Network & Updates
  if (showCat("network")) {
    const updSec = t("更新", "更新", "Updates");
    const updRows: React.ReactNode[] = [];

    const auLbl = t("自動更新", "自动更新", "Auto Update");
    if (matchesQuery(query, updSec, auLbl, "auto update version 自動更新 自动更新")) {
      updRows.push(
        <div key="auto-update" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{auLbl}</div>
          </div>
          <button
            type="button"
            aria-pressed={autoUpdate}
            className={clsx(styles.toggle, autoUpdate && styles["toggle--on"])}
            onClick={() => setAutoUpdate((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    const chLbl = t("更新頻道", "更新频道", "Update Channel");
    if (matchesQuery(query, updSec, chLbl, "update channel release pre-release beta 更新頻道 正式版 測試版 频道 测试版")) {
      updRows.push(
        <div key="channel" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{chLbl}</div>
          </div>
          <div className={styles.seg}>
            {(
              [
                ["release", t("正式版", "正式版", "Release")],
                ["pre-release", t("測試版", "测试版", "Pre-release")],
              ] as const
            ).map(([val, lbl]) => (
              <button
                key={val}
                type="button"
                className={clsx(styles.segItem, updateChannel === val && styles["segItem--on"])}
                onClick={() => setUpdateChannel(val)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>,
      );
    }

    const ghLbl = t("GitHub 直連加速", "GitHub 直连加速", "GitHub direct connection");
    const ghDesc = t(
      "更新時若無法直接連上 GitHub，會改用社群維護的 GitHub hosts 清單直連，不會改動系統 hosts 檔。",
      "更新时若无法直接连上 GitHub，会改用社区维护的 GitHub hosts 列表直连，不会改动系统 hosts 文件。",
      "When an update can't reach GitHub directly, connect via community-maintained GitHub IPs without touching system hosts.",
    );
    if (matchesQuery(query, updSec, ghLbl, ghDesc, "github hosts direct mirror ghproxy 直連 加速 直连")) {
      updRows.push(
        <div key="gh-hosts" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{ghLbl}</div>
            <div className={styles.rowDesc}>{ghDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={githubHosts}
            className={clsx(styles.toggle, githubHosts && styles["toggle--on"])}
            onClick={() => setGithubHosts((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    if (updRows.length > 0) {
      sections.push(
        <section key="sec-updates" className={styles.sec}>
          <h3>{updSec}</h3>
          <div className={styles.card}>{updRows}</div>
        </section>,
      );
    }

    const netSec = t("連線", "连接", "Connection");
    const wvLbl = t("VPN／加速器連線修復", "VPN／加速器连接修复", "VPN / accelerator fix");
    const wvDesc = t(
      "開啟後會在背景啟動 MapleStory.exe 連線代理，與「客戶端管理 → 遊戲 VPN／加速器模式」同步，讓登入、內嵌網頁與下載修復全部自動走遊戲加速器通道，免手動改名。",
      "开启后会在后台启动 MapleStory.exe 连接代理，与「客户端管理 → 游戏 VPN／加速器模式」同步，让登录、内嵌网页与下载修复全部自动走游戏加速器通道，免手动改名。",
      "Spawns a background MapleStory.exe proxy helper (synced with Client Manager's Gaming VPN mode) so login, embedded webviews, and client downloads route through your game accelerator automatically without renaming.",
    );
    if (matchesQuery(query, netSec, wvLbl, wvDesc, "vpn proxy webview accelerator uu 加速器 連線修復 连接修复 代理")) {
      sections.push(
        <section key="sec-network" className={styles.sec}>
          <h3>{netSec}</h3>
          <div className={styles.card}>
            <div className={styles.row}>
              <div className={styles.rowInfo}>
                <div className={styles.rowTitleRow}>
                  <span className={styles.rowTitle}>{wvLbl}</span>
                  <span className={clsx(styles.pill, styles["pill--accent"])}>
                    {t("與客戶端管理同步", "与客户端管理同步", "Synced with Client Manager")}
                  </span>
                </div>
                <div className={styles.rowDesc}>{wvDesc}</div>
              </div>
              <button
                type="button"
                aria-pressed={webviewProxy}
                className={clsx(styles.toggle, webviewProxy && styles["toggle--on"])}
                onClick={() => setWebviewProxy((v) => !v)}
              >
                <i />
              </button>
            </div>
          </div>
        </section>,
      );
    }
  }

  // 5. Privacy & Advanced
  if (showCat("privacy")) {
    const winSec = t("視窗", "窗口", "Window");
    const cbLbl = t("關閉視窗時", "关闭窗口时", "On window close");
    const cbDesc = t(
      "設定按下關閉時的行為；選「每次詢問」會在關閉時彈出選項。",
      "设定按下关闭时的行为；选「每次询问」会在关闭时弹出选项。",
      "What happens when you close the window; “Ask every time” shows a prompt on close.",
    );
    if (matchesQuery(query, winSec, cbLbl, cbDesc, "close behavior ask quit tray 關閉視窗 系統匣 托盤 托盘 最小化")) {
      sections.push(
        <section key="sec-window" className={styles.sec}>
          <h3>{winSec}</h3>
          <div className={styles.card}>
            <div className={styles.row}>
              <div className={styles.rowInfo}>
                <div className={styles.rowTitle}>{cbLbl}</div>
                <div className={styles.rowDesc}>{cbDesc}</div>
              </div>
              <div className={styles.seg}>
                {(
                  [
                    ["ask", t("每次詢問", "每次询问", "Ask")],
                    ["quit", t("結束程式", "退出程序", "Quit")],
                    ["tray", t("系統匣", "托盘", "Tray")],
                  ] as const
                ).map(([val, lbl]) => (
                  <button
                    key={val}
                    type="button"
                    className={clsx(styles.segItem, closeBehavior === val && styles["segItem--on"])}
                    onClick={() => setCloseBehavior(val)}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </section>,
      );
    }

    const privSec = t("隱私", "隐私", "Privacy");
    const privRows: React.ReactNode[] = [];
    const hideLbl = t("隱藏帳號名稱", "隐藏账号名称", "Hide account names");
    const hideDesc = t(
      "將帳號列表與分頁的名稱／編號模糊處理，避免截圖時外洩（滑鼠移上去可暫時顯示）。",
      "将账号列表与分页的名称／编号模糊处理，避免截图时泄露（鼠标移上去可临时显示）。",
      "Blur account names / IDs in the account list and tabs so they aren't leaked in screenshots (hover to reveal).",
    );
    if (matchesQuery(query, privSec, hideLbl, hideDesc, "hide account names blur privacy screenshot 隱藏 帳號 模糊 截圖 隐私")) {
      privRows.push(
        <div key="hide-accounts" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{hideLbl}</div>
            <div className={styles.rowDesc}>{hideDesc}</div>
          </div>
          <button
            type="button"
            aria-pressed={hideAccounts}
            className={clsx(styles.toggle, hideAccounts && styles["toggle--on"])}
            onClick={() => setHideAccounts((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    const incogLbl = t("GamaPass 無痕模式", "GamaPass 无痕模式", "GamaPass Incognito Mode");
    if (matchesQuery(query, privSec, incogLbl, "gamapass gamepass incognito private 無痕 无痕")) {
      privRows.push(
        <div key="incognito" className={styles.row}>
          <div className={styles.rowInfo}>
            <div className={styles.rowTitle}>{incogLbl}</div>
          </div>
          <button
            type="button"
            aria-pressed={incognito}
            className={clsx(styles.toggle, incognito && styles["toggle--on"])}
            onClick={() => setIncognito((v) => !v)}
          >
            <i />
          </button>
        </div>,
      );
    }

    if (privRows.length > 0) {
      sections.push(
        <section key="sec-privacy" className={styles.sec}>
          <h3>{privSec}</h3>
          <div className={styles.card}>{privRows}</div>
        </section>,
      );
    }

    const dbgSec = t("除錯", "调试", "Debugging");
    const dbgLbl = t("除錯主控台", "调试控制台", "Debug Console");
    if (matchesQuery(query, dbgSec, dbgLbl, "debug console logging logs 除錯 主控台 调试 控制台 日誌")) {
      sections.push(
        <section key="sec-debug" className={styles.sec}>
          <h3>{dbgSec}</h3>
          <div className={styles.card}>
            <div className={styles.row}>
              <div className={styles.rowInfo}>
                <div className={styles.rowTitle}>{dbgLbl}</div>
              </div>
              <button
                type="button"
                aria-pressed={debugConsole}
                className={clsx(styles.toggle, debugConsole && styles["toggle--on"])}
                onClick={() => setDebugConsole((v) => !v)}
              >
                <i />
              </button>
            </div>
          </div>
        </section>,
      );
    }
  }

  const settingsHeader =
    tab === "settings" ? (
      <div className={styles.header}>
        <div className={styles.headerTop}>
          <div className={styles.headerMeta}>
            <div className={styles.headerTitle}>{t("設定", "设置", "Settings")}</div>
            <div className={styles.headerSub}>
              {t(
                "外觀、遊戲路徑、啟動行為與進階偏好",
                "外观、游戏路径、启动行为与高级偏好",
                "Appearance, game paths, launch behavior, and advanced preferences",
              )}
            </div>
          </div>
          <div className={styles.searchWrap}>
            <svg
              viewBox="0 0 24 24"
              width="12"
              height="12"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              className={clsx(styles.searchIcon, hasQuery && styles["searchIcon--on"])}
              aria-hidden="true"
            >
              <circle cx="11" cy="11" r="7" />
              <line x1="20" y1="20" x2="16.65" y2="16.65" />
            </svg>
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("搜尋設定項目…", "搜索设置项…", "Search settings…")}
              className={styles.searchInput}
              {...NATIVE_INPUT}
            />
            {hasQuery && (
              <button
                type="button"
                className={styles.searchClear}
                aria-label={t("清除搜尋", "清除搜索", "Clear search")}
                onClick={() => setSearch("")}
              >
                <svg viewBox="0 0 12 12" width="9.5" height="9.5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
                  <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />
                </svg>
              </button>
            )}
          </div>
        </div>
        <div className={styles.pills}>
          {categories.map((c) => {
            const active = !hasQuery && category === c.key;
            return (
              <button
                key={c.key}
                type="button"
                className={clsx(styles.catPill, active && styles["catPill--on"])}
                onClick={() => {
                  setCategory(c.key);
                  if (hasQuery) setSearch("");
                }}
              >
                {c.label}
              </button>
            );
          })}
        </div>
      </div>
    ) : undefined;

  const coach = (() => {
    if (focus === "path") {
      if (done)
        return t(
          "已指定遊戲路徑，啟動時會優先使用此位置；也可試試頂部的搜尋欄或切換「外觀」、「連線與更新」分類。",
          "已指定游戏路径，启动时会优先使用此位置；也可试试顶部的搜索栏或切换「外观」、「连接与更新」分类。",
          "Game path set — MapleLink uses it first on launch. You can also try the search bar or switch to Appearance / Network & Updates.",
        );
      if (tab !== "settings") return t("按左側「系統」下的「設定」。", "点左侧「系统」下的「设置」。", "Click Settings under System on the left.");
      if (category !== "game" && category !== "all" && !hasQuery)
        return t("按頂部的「遊戲與路徑」分類膠囊（或用搜尋欄找「路徑」）。", "点顶部的「游戏与路径」分类胶囊（或用搜索栏找「路径」）。", "Click the Game & Paths filter pill (or search “path”).");
      return t(
        "按「自動偵測」或「瀏覽」即可指定 MapleStory.exe，也支援直接搜尋或切換上方分類預覽主題色與各項設定。",
        "点「自动检测」或「浏览」即可指定 MapleStory.exe，也支持直接搜索或切换上方分类预览主题色与各项设置。",
        "Click Auto-detect or Browse to set MapleStory.exe, or explore categories and search above.",
      );
    }
    if (done)
      return killPatcher
        ? t("已開啟。啟動遊戲時會自動關閉 Patcher.exe，平時建議保持關閉。", "已开启。启动游戏时会自动关闭 Patcher.exe，平时建议保持关闭。", "On. Patcher.exe is closed as the game starts. Leave it off normally.")
        : t("已關閉，恢復正常更新。", "已关闭，恢复正常更新。", "Off. Updates run as normal.");
    if (tab !== "settings") return t("按左側「系統」下的「設定」。", "点左侧「系统」下的「设置」。", "Click Settings under System on the left.");
    if (category !== "launch" && category !== "all" && !hasQuery)
      return t("按頂部的「啟動與登入」分類膠囊。", "点顶部的「启动与登录」分类胶囊。", "Click the Launch & Login filter pill at the top.");
    return t(
      "進階項目已整合在統一設定中心：切換「阻止遊戲自動更新」右邊的開關。",
      "高级项目已整合在统一设置中心：切换「阻止游戏自动更新」右边的开关。",
      "Advanced options now live in unified Settings: flip the switch beside Block Game Auto-Update.",
    );
  })();

  return (
    <div className={clsx("demo", styles.demo)}>
      <UiFrame width={750} height={520}>
        <UiToolbox tab={tab} onTabChange={setTab} header={settingsHeader} light={theme === "light"} windowStyle={windowStyle}>
          {tab === "settings" ? (
            sections.length > 0 ? (
              <div className={styles.st}>{sections}</div>
            ) : (
              <div className={styles.emptySearch}>
                <svg
                  viewBox="0 0 24 24"
                  width="20"
                  height="20"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  aria-hidden="true"
                >
                  <circle cx="11" cy="11" r="7" />
                  <line x1="20" y1="20" x2="16.65" y2="16.65" />
                </svg>
                <div className={styles.emptyTitle}>
                  {t(`找不到符合「${search.trim()}」的設定`, `找不到符合「${search.trim()}」的设置`, `No settings matching “${search.trim()}”`)}
                </div>
                <div className={styles.emptyHint}>
                  {t(
                    "可試試「路徑」、「主題」、「加速」、「OTP」或「托盤」等關鍵字",
                    "可试试「路径」、「主题」、「加速」、「OTP」或「托盘」等关键字",
                    "Try keywords like “path”, “theme”, “proxy”, “OTP”, or “tray”",
                  )}
                </div>
                <button type="button" className={styles.accentBtn} onClick={() => setSearch("")}>
                  {t("清除搜尋", "清除搜索", "Clear search")}
                </button>
              </div>
            )
          ) : (
            <div className={styles.st__empty}>
              {t(
                "此示範展示新版「設定」統一設定中心，請按左側「設定」返回。",
                "此示范展示新版「设置」统一设置中心，请点左侧「设置」返回。",
                "This demo showcases the unified Settings hub. Click Settings on the left to return.",
              )}
            </div>
          )}

          {toast && <div className={styles.toast}>{toast}</div>}
        </UiToolbox>
      </UiFrame>
      <UiCoach done={done} action={done ? <button onClick={reset}>{t("再試一次", "再试一次", "Try again")}</button> : undefined}>
        {coach}
      </UiCoach>
    </div>
  );
}
