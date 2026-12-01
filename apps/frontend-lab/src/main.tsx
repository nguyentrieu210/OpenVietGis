import {StrictMode, Suspense, lazy, useEffect, useState} from "react";
import {createRoot} from "react-dom/client";
import {ConfigProvider, Spin} from "@openvietgis/ui-react/arco";
import {enUS, viVN} from "@openvietgis/ui-react/arco-theme";
import {applyPreferences, defaults, preferenceKey, readPreferences, writePreferences, type Preferences} from "@openvietgis/ui-react/preferences/model";
import LandingPage from "./LandingPage";
import "../../../packages/design-tokens/generated/arco-foundations.css";
import "./styles.css";

const Workspace = lazy(() => import("./App"));
const account = "frontend-lab";
const currentPage = () => /^\/app(?:\/|$)/.test(location.pathname) ? "workspace" : "landing";

function Root() {
  const [page, setPage] = useState(currentPage);
  const [preferences, setPreferences] = useState<Preferences>(() => {
    try {
      return localStorage.getItem(preferenceKey(account))
        ? readPreferences(localStorage, account)
        : {...defaults, theme: "light"};
    } catch {
      return {...defaults, theme: "light"};
    }
  });

  useEffect(() => {
    const update = () => setPage(currentPage());
    window.addEventListener("popstate", update);
    return () => window.removeEventListener("popstate", update);
  }, []);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => {
      const dark = preferences.theme === "dark" || (preferences.theme === "system" && media.matches);
      document.body.setAttribute("arco-theme", dark ? "dark" : "light");
      document.body.classList.add("ovg-arco-theme");
      document.documentElement.style.colorScheme = dark ? "dark" : "light";
    };
    applyPreferences(document.documentElement, preferences);
    sync();
    media.addEventListener("change", sync);
    try { writePreferences(localStorage, account, preferences); } catch { /* storage may be unavailable */ }
    return () => media.removeEventListener("change", sync);
  }, [preferences]);

  useEffect(() => {
    document.title = page === "workspace" ? "OpenVietGIS · Frontend Lab" :
      preferences.locale === "vi" ? "OpenVietGIS — Một nền tảng. Mọi chiều không gian." :
        "OpenVietGIS — One platform. Every spatial dimension.";
  }, [page, preferences.locale]);

  const openWorkspace = () => {
    history.pushState(null, "", "/app");
    setPage("workspace");
    window.scrollTo(0, 0);
  };
  const openLanding = () => {
    history.pushState(null, "", "/");
    setPage("landing");
    window.scrollTo(0, 0);
  };

  return <ConfigProvider locale={preferences.locale === "vi" ? viVN : enUS} size="default">
    <div className="ovg-arco-theme">
      {page === "workspace" ?
        <Suspense fallback={<div className="lab-loading"><Spin tip="OpenVietGIS" /></div>}>
          <Workspace onHome={openLanding} />
        </Suspense> :
        <LandingPage preferences={preferences} onPreferences={setPreferences} onOpenWorkspace={openWorkspace} />}
    </div>
  </ConfigProvider>;
}

createRoot(document.getElementById("root")!).render(<StrictMode><Root /></StrictMode>);
