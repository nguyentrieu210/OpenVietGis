import {useCallback, useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import type {useAccountDialog} from "./AccountDialog";
import {GoogleLink} from "./GoogleLink";
import {signedInProfile, type SignedInProfile} from "./account-api";

type Session =
  | {kind: "loading" | "guest" | "unavailable"}
  | ({kind: "signed-in"} & SignedInProfile);

const identityLogoutPath = "/auth/v1/oidc/logout";
const logoutOptions = {cache: "no-store", credentials: "same-origin", mode: "same-origin"} as const;

async function identityLogoutToken() {
  const session = await fetch("/auth/v1/oidc/sessioninfo/xsrf", {...logoutOptions, redirect: "error"});
  if (session.status === 401) return;
  if (!session.ok) throw new Error("logout");
  const {csrf_token: token} = await session.json();
  if (typeof token !== "string" || !token) throw new Error("logout");
  return token;
}

async function endIdentitySession(token: string | undefined) {
  if (!token) return;
  const response = await fetch(identityLogoutPath, {
    ...logoutOptions,
    method: "POST",
    redirect: "manual",
    headers: {"X-CSRF-TOKEN": token},
    body: new URLSearchParams()
  });
  // The service clears its cookie and redirects on success. Fetch applies the
  // cookie before returning the manual redirect, so no document is needed.
  if (response.type !== "opaqueredirect" && !response.ok) throw new Error("logout");
}

export function useAccountSession() {
  const [session, setSession] = useState<Session>({kind: "loading"});
  const [busy, setBusy] = useState(false);
  const [logoutFailed, setLogoutFailed] = useState(false);
  const sequence = useRef(0);
  const refresh = useCallback(async () => {
    const id = ++sequence.current;
    let next: Session;
    try {
      const response = await fetch("/api/v1/me", {cache: "no-store"});
      if (response.status === 401) {
        next = {kind: "guest"};
      } else {
        if (!response.ok) throw new Error("session");
        next = {kind: "signed-in", ...signedInProfile(await response.json())};
      }
    } catch {
      next = {kind: "unavailable"};
    }
    if (id === sequence.current) setSession(next);
  }, []);
  useEffect(() => {
    void refresh();
    const restored = (event: PageTransitionEvent) => { if (event.persisted) void refresh(); };
    window.addEventListener("pageshow", restored);
    window.addEventListener("focus", refresh);
    return () => {
      ++sequence.current;
      window.removeEventListener("pageshow", restored);
      window.removeEventListener("focus", refresh);
    };
  }, [refresh]);
  async function signOut() {
    if (busy) return;
    setBusy(true);
    setLogoutFailed(false);
    try {
      const [csrf, identityToken] = await Promise.all([
        fetch("/api/v1/auth/csrf", logoutOptions), identityLogoutToken()
      ]);
      if (!csrf.ok && csrf.status !== 401) throw new Error("csrf");
      await endIdentitySession(identityToken);
      if (csrf.status !== 401) {
        const {token} = await csrf.json();
        if (typeof token !== "string" || !token) throw new Error("csrf");
        const done = await fetch("/api/v1/auth/logout", {
          method: "POST", headers: {"X-OpenVietGIS-CSRF": token}
        });
        if (!done.ok && done.status !== 401) throw new Error("logout");
      }
      ++sequence.current;
      setSession({kind: "guest"});
      return true;
    } catch {
      setLogoutFailed(true);
    } finally {
      setBusy(false);
    }
  }
  async function onSignedIn(profile?: SignedInProfile) {
    if (!profile) return refresh();
    ++sequence.current;
    setSession({kind: "signed-in", ...profile});
  }
  return {session, busy, logoutFailed, refresh, onSignedIn, signOut};
}

export function AccountActions({account, dialog, lang, mobile = false}: {
  account: ReturnType<typeof useAccountSession>; lang: "vi" | "en"; mobile?: boolean
  dialog: ReturnType<typeof useAccountDialog>;
}) {
  const {session, busy, logoutFailed, signOut, refresh} = account;
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  if (session.kind === "loading") return null;
  if (session.kind === "unavailable") return <Button onClick={refresh}>{t("Thử lại kết nối", "Retry connection")}</Button>;
  if (session.kind === "signed-in") return <>
    <span className={mobile ? undefined : "landing-account-action"}>{session.name}</span>
    <GoogleLink lang={lang} disabled={busy} className={mobile ? undefined : "landing-account-action"} />
    <Button className={mobile ? undefined : "landing-account-action"} loading={busy} onClick={signOut}>{t("Đăng xuất", "Sign out")}</Button>
    {logoutFailed && <span role="alert">{t("Đăng xuất chưa thành công. Hãy thử lại.", "Sign-out failed. Please retry.")}</span>}
  </>;
  return <>
    <Button className={mobile ? undefined : "landing-register"} type="text" href="/register" onClick={e => dialog.open("register", e)}>{t("Đăng ký", "Register")}</Button>
    <Button className={mobile ? undefined : "landing-sign-in"} type="primary" href="/login" onClick={e => dialog.open("login", e)}>{t("Đăng nhập", "Sign in")}</Button>
  </>;
}
