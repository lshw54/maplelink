import clsx from "clsx";
import React from "react";
import { useT } from "./i18n";
import UiFrame from "./UiFrame";
import UiCoach from "./UiCoach";
import styles from "./DemoBlank.module.css";

/**
 * What an embedded webview popup (reCAPTCHA / GamaPass / built-in browser)
 * looks like on a PC without WebView2: the popup stays plain white or closes.
 */
export default function DemoBlank() {
  const t = useT();
  return (
    <div className={clsx("demo", styles.demo)}>
      <UiFrame width={350} height={300}>
        <div className={styles.bl}>
          <div className={styles.bl__bar}>
            <span>MapleLink</span>
            <span className={styles.bl__ctl}>−  □  ✕</span>
          </div>
          <div className={styles.bl__page}></div>
        </div>
      </UiFrame>
      <UiCoach>
        {t(
          "新版主介面已改為原生渲染，不需 WebView2 即可開啟；僅當內嵌驗證視窗（如 GamaPass／reCAPTCHA）一片白或無法開啟時，才需安裝 WebView2。",
          "新版主界面已改为原生渲染，无需 WebView2 即可打开；仅当内嵌验证窗口（如 GamaPass／reCAPTCHA）一片白或无法打开时，才需安装 WebView2。",
          "The native main UI starts without WebView2; only if an embedded popup (GamaPass / reCAPTCHA) stays blank or fails to open do you need to install WebView2.",
        )}
      </UiCoach>
    </div>
  );
}
