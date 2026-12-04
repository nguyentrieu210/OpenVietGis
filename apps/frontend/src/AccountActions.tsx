import {useEffect, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import type {useAccountDialog} from "./AccountDialog";
import {useSession} from "../../frontend-lab/src/session";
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
  const {state,refresh:refreshSession,expire}=useSession();
  const [busy,setBusy]=useState(false);
  const [logoutFailed,setLogoutFailed]=useState(false);
  const session:Session=state.status==="active"&&state.account
    ? {kind:"signed-in",...signedInProfile(state.account)}
    : {kind:state.status==="anonymous"?"guest":state.status==="idle"||state.status==="checking"?"loading":"unavailable"};
  const refresh=async()=>{await refreshSession();};
  useEffect(()=>{void refreshSession();const restored=(event:PageTransitionEvent)=>{if(event.persisted)void refreshSession();};const focus=()=>{void refreshSession()};window.addEventListener("pageshow",restored);window.addEventListener("focus",focus);return()=>{window.removeEventListener("pageshow",restored);window.removeEventListener("focus",focus);};},[refreshSession]);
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
      expire();
      return true;
    } catch {
      setLogoutFailed(true);
    } finally {
      setBusy(false);
    }
  }
  async function onSignedIn(profile?: SignedInProfile) {
    let confirmed=await refreshSession();
    if(confirmed.status==="anonymous"&&profile)confirmed=await refreshSession();
    if(confirmed.status!=="active"||!confirmed.account||(profile&&confirmed.account.id!==profile.id))throw Error("session");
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
