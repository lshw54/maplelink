import React, { type CSSProperties, type ReactNode } from "react";
import clsx from "clsx";
import { useT } from "./i18n";
import UiTitlebar from "./UiTitlebar";
import styles from "./UiToolbox.module.css";

export type ToolboxTabKey =
  | "tools"
  | "announcements"
  | "account_manager"
  | "gamapass"
  | "settings"
  | "about";

function NavIcon({ name }: { name: ToolboxTabKey }) {
  const common = {
    viewBox: "0 0 24 24",
    width: 14,
    height: 14,
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 2,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    "aria-hidden": true,
  };
  switch (name) {
    case "tools":
      return (
        <svg {...common}>
          <path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />
        </svg>
      );
    case "announcements":
      return (
        <svg {...common}>
          <path d="M3 11l18-5v12L3 13v-2z" />
          <path d="M11.6 16.8a3 3 0 1 1-5.8-1.6" />
        </svg>
      );
    case "account_manager":
      return (
        <svg {...common}>
          <path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2" />
          <circle cx="9" cy="7" r="4" />
          <path d="M23 21v-2a4 4 0 0 0-3-3.87" />
          <path d="M16 3.13a4 4 0 0 1 0 7.75" />
        </svg>
      );
    case "gamapass":
      return (
        <svg {...common}>
          <circle cx="7.5" cy="15.5" r="5.5" />
          <path d="M21 2l-9.6 9.6" />
          <path d="M15.5 7.5l3 3L22 7l-3-3" />
        </svg>
      );
    case "settings":
      return (
        <svg {...common}>
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
      );
    case "about":
      return (
        <svg {...common}>
          <circle cx="12" cy="12" r="10" />
          <line x1="12" y1="16" x2="12" y2="12" />
          <line x1="12" y1="8" x2="12.01" y2="8" />
        </svg>
      );
  }
}

/**
 * Native GPUI toolbox shell (750×490): title bar, 164px grouped sidebar
 * (General / Account / System) with rounded active surface + 3px left bar +
 * pinned arrow back button, sticky right page header, and scrollable body.
 */
export default function UiToolbox({
  tab,
  onTabChange,
  header,
  children,
  titlebarHint = null,
  onTitlebarClient,
  light = false,
  windowStyle,
}: {
  tab: string;
  onTabChange: (key: ToolboxTabKey) => void;
  /** Optional custom sticky header (used by the Unified Settings Hub). */
  header?: ReactNode;
  children?: ReactNode;
  /** Passed through to the title bar, for demos about a shortcut up there. */
  titlebarHint?: "client" | null;
  onTitlebarClient?: () => void;
  /** Light palette preview inside the demo window. */
  light?: boolean;
  /** Optional CSS variable overrides (e.g. custom accent preset preview). */
  windowStyle?: CSSProperties;
}) {
  const t = useT();

  const NAV_GROUPS: {
    group: string;
    items: { key: ToolboxTabKey; label: string; subtitle: string }[];
  }[] = [
    {
      group: t("一般", "常规", "General"),
      items: [
        {
          key: "tools",
          label: t("工具", "工具", "Tools"),
          subtitle: t(
            "客戶端修復、本機資料與系統清理工具",
            "客户端修复、本地数据与系统清理工具",
            "Client repair, local data, and system utilities",
          ),
        },
        {
          key: "announcements",
          label: t("公告", "公告", "Announcements"),
          subtitle: t(
            "專案開發動態與重要安全通知",
            "项目开发动态与重要安全通知",
            "Project updates and important security notices",
          ),
        },
      ],
    },
    {
      group: t("帳號", "账号", "Account"),
      items: [
        {
          key: "account_manager",
          label: t("帳號管理", "账号管理", "Account Manager"),
          subtitle: t(
            "檢視、匯出或匯入已儲存的登入帳號",
            "查看、导出或导入已保存的登录账号",
            "View, export, or import saved login accounts",
          ),
        },
        {
          key: "gamapass",
          label: "GamaPass",
          subtitle: t(
            "管理 Passkey 驗證來源與密碼管理器擴充",
            "管理 Passkey 验证来源与密码管理器扩展",
            "Manage Passkey sources and password manager extensions",
          ),
        },
      ],
    },
    {
      group: t("系統", "系统", "System"),
      items: [
        {
          key: "settings",
          label: t("設定", "设置", "Settings"),
          subtitle: t(
            "外觀、遊戲路徑、啟動行為與進階偏好",
            "外观、游戏路径、启动行为与高级偏好",
            "Appearance, game paths, launch behavior, and advanced preferences",
          ),
        },
        {
          key: "about",
          label: t("關於", "关于", "About"),
          subtitle: t(
            "版本資訊、更新檢查與社群連結",
            "版本信息、更新检查与社区链接",
            "Version info, updates, and community links",
          ),
        },
      ],
    },
  ];

  const activeMeta =
    NAV_GROUPS.flatMap((g) => g.items).find((x) => x.key === tab) ?? NAV_GROUPS[0].items[0];

  return (
    <div className={clsx("ml", light && "ml-light", styles.tbx)} style={windowStyle}>
      <div className="ml-glow"></div>
      <UiTitlebar page="main" region="HK" hint={titlebarHint} onClient={onTitlebarClient} />
      <div className={styles.tbx__body}>
        <nav className={styles.tbx__nav} aria-label={t("工具箱導覽", "工具箱导航", "Toolbox navigation")}>
          <div className={styles.tbx__groups}>
            {NAV_GROUPS.map((g, gIdx) => (
              <div key={g.group} className={clsx(styles.tbx__group, gIdx > 0 && styles["tbx__group--spaced"])}>
                <div className={styles.tbx__groupLabel}>{g.group}</div>
                {g.items.map((x) => {
                  const active = x.key === tab;
                  return (
                    <button
                      key={x.key}
                      type="button"
                      className={clsx(styles.tbx__tab, active && styles["tbx__tab--on"])}
                      onClick={() => onTabChange(x.key)}
                    >
                      <span className={styles.tbx__icon}>
                        <NavIcon name={x.key} />
                      </span>
                      <span className={styles.tbx__label}>{x.label}</span>
                    </button>
                  );
                })}
              </div>
            ))}
          </div>
          <div className={styles.tbx__foot}>
            <span className={styles.tbx__back}>
              <svg
                viewBox="0 0 16 16"
                width="12"
                height="12"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.6"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M10 3.5L5.5 8 10 12.5" />
              </svg>
              <span>{t("返回", "返回", "Back")}</span>
            </span>
          </div>
        </nav>

        <div className={styles.tbx__pane}>
          {header !== undefined ? (
            header
          ) : (
            <div className={styles.tbx__header}>
              <div className={styles.tbx__headerTitle}>{activeMeta.label}</div>
              <div className={styles.tbx__headerSub}>{activeMeta.subtitle}</div>
            </div>
          )}
          <div className={styles.tbx__content}>{children}</div>
        </div>
      </div>
    </div>
  );
}
