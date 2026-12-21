import React from "react";
import clsx from "clsx";
import { useT } from "./i18n";
import styles from "./UiTitlebar.module.css";

/**
 * The 34px native GPUI title bar. On the sign-in page it carries the classic
 * maple leaf toggle and the region code (both clickable); everywhere else just
 * the region code, client manager shortcut, toolbox icon, and window controls.
 */
export default function UiTitlebar({
  page,
  region,
  classic = false,
  hint = null,
  onToggleRegion,
  onToggleClassic,
  onClient,
}: {
  page: "login" | "main";
  region: "HK" | "TW";
  classic?: boolean;
  hint?: "region" | "client" | null;
  onToggleRegion?: () => void;
  onToggleClassic?: () => void;
  /** Given only where the demo is about the client manager shortcut. */
  onClient?: () => void;
}) {
  const t = useT();
  return (
    <div className={styles.tb}>
      <span className={styles.brand}>MAPLELINK</span>
      {page === "login" ? (
        <>
          <button
            className={clsx(styles.btn, classic && styles.on)}
            title={t("懷舊服", "怀旧服", "Classic")}
            onClick={onToggleClassic}
          >
            <svg
              viewBox="0 0 24 24"
              width="13"
              height="13"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.8"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M12 2L9.5 7.5L5 6L7 11L3 13L7.5 16L6.5 19L11.5 18V22H12.5V18L17.5 19L16.5 16L21 13L17 11L19 6L14.5 7.5L12 2Z" />
            </svg>
            {classic && <i className={styles.under} />}
          </button>
          <button
            className={clsx(styles.btn, hint === "region" && "ml-hint")}
            title={t("切換地區", "切换地区", "Toggle region")}
            onClick={onToggleRegion}
          >
            {region}
            {!classic && <i className={styles.under} />}
          </button>
        </>
      ) : (
        <span className={clsx(styles.btn, styles.faint)}>{region}</span>
      )}
      <button
        className={clsx(styles.btn, hint === "client" && "ml-hint")}
        title={t("遊戲客戶端管理", "游戏客户端管理", "Game client manager")}
        onClick={onClient}
      >
        <svg
          viewBox="0 0 16 16"
          width="13"
          height="13"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M8 2v7" />
          <path d="M5 6.5 8 9.5l3-3" />
          <path d="M2.5 10.5v1.5a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5v-1.5" />
        </svg>
      </button>
      <span className={styles.btn} title={t("工具箱", "工具箱", "Toolbox")}>
        <svg
          viewBox="0 0 24 24"
          width="13"
          height="13"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />
        </svg>
      </span>
      <span className={styles.btn} aria-hidden="true">
        <svg viewBox="0 0 12 12" width="11" height="11" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round">
          <path d="M2 6h8" />
        </svg>
      </span>
      <span className={clsx(styles.btn, styles.close)} aria-hidden="true">
        <svg viewBox="0 0 12 12" width="11" height="11" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round">
          <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />
        </svg>
      </span>
    </div>
  );
}
