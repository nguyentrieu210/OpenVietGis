import {useEffect, useRef, useState, type MouseEvent as ReactMouseEvent} from "react";
import {Modal} from "@openvietgis/ui-react/arco";
import {AccountForm} from "./AccountForm";
import type {SignedInProfile} from "./account-api";
import {brandMark} from "./Brand";
import "./account-dialog.css";

export type AccountMode = "login" | "register";

function routeMode(): AccountMode | null {
  if (location.pathname === "/login") return "login";
  if (location.pathname === "/register") return "register";
  return null;
}

export function useAccountDialog() {
  const [mode, setMode] = useState(routeMode);
  const trigger = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const sync = () => setMode(routeMode());
    window.addEventListener("popstate", sync);
    return () => window.removeEventListener("popstate", sync);
  }, []);

  function open(next: AccountMode, event: Event | ReactMouseEvent<HTMLElement>) {
    const click = "nativeEvent" in event ? event.nativeEvent : event;
    if (!(click instanceof MouseEvent) || click.defaultPrevented || click.button !== 0 ||
        click.ctrlKey || click.metaKey || click.shiftKey || click.altKey) return;
    event.preventDefault();
    if (mode) {
      history.replaceState(history.state, "", "/" + next + location.search);
    } else {
      trigger.current = event.currentTarget instanceof HTMLElement ? event.currentTarget : null;
      history.pushState({landingAccountDialog: true}, "", "/" + next);
    }
    setMode(next);
  }

  function close() {
    if (history.state?.landingAccountDialog) {
      history.back();
    } else {
      history.replaceState(null, "", "/");
      setMode(null);
    }
  }

  function restoreFocus() {
    const prior = trigger.current;
    const fallback = document.querySelector<HTMLElement>(".landing-menu-toggle");
    if (prior?.isConnected && prior.getClientRects().length) prior.focus({preventScroll: true});
    else if (fallback?.getClientRects().length) fallback.focus({preventScroll: true});
    else document.querySelector<HTMLElement>('.landing-actions a[href="/login"]')?.focus({preventScroll: true});
  }

  return {mode, open, close, restoreFocus};
}

export function AccountDialog({dialog, lang, onSignedIn}: {
  dialog: ReturnType<typeof useAccountDialog>;
  lang: "vi" | "en"; onSignedIn: (profile?: SignedInProfile) => Promise<void>;
}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const register = dialog.mode === "register";
  const title = register ? t("Tạo tài khoản OpenVietGIS", "Create an OpenVietGIS account") : t("Đăng nhập OpenVietGIS", "Sign in to OpenVietGIS");
  const other = register ? "login" : "register";

  return <Modal visible={dialog.mode !== null}
    title={<span className="ovg-auth-title"><img src={brandMark} width="32" height="32" alt="" />{title}</span>}
    footer={null} onCancel={dialog.close}
    className="ovg-account-dialog ovg-auth-entry" wrapClassName="ovg-account-wrap" focusLock escToExit
    afterClose={dialog.restoreFocus}>
    {dialog.mode && <AccountForm key={dialog.mode} mode={dialog.mode} lang={lang} onSignedIn={onSignedIn} />}
    <p className="ovg-account-switch">
      {register ? t("Đã có tài khoản?", "Already have an account?") : t("Chưa có tài khoản?", "New to OpenVietGIS?")}{" "}
      <a href={"/" + other} onClick={event => dialog.open(other, event)}>
        {register ? t("Đăng nhập", "Sign in") : t("Đăng ký", "Register")}
      </a>
    </p>
  </Modal>;
}
