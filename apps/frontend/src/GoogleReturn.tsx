import {useEffect, useState} from "react";
import {Button, Modal} from "@openvietgis/ui-react/arco";
import {AccountVerification} from "./AccountVerification";
import {brandMark} from "./Brand";
import {finishGoogleSignIn, googleFlowKey, googleReturnFlow, type LoginMfa} from "./account-api";
import {finishGooglePopup} from "./google-popup";
import "./account-dialog.css";

function operatorCallback() {
  // Stock account linking and login use their own per-tab entry URL and PKCE storage.
  if (sessionStorage.getItem(googleFlowKey) || !localStorage.getItem("provider_token") ||
      !localStorage.getItem("pkce_verifier_upstream")) return;
  const source = new URL(sessionStorage.getItem("provider_login_page") || "/", location.origin);
  if (source.origin !== location.origin ||
      !["/auth/v1/account", "/auth/v1/oidc/authorize", "/auth/v1/users/register"].includes(source.pathname)) return;
  const callback = new URL(location.href);
  if (!callback.searchParams.get("state") ||
      (!callback.searchParams.get("code") && !callback.searchParams.get("error"))) return;
  callback.searchParams.set("ovg_provider_ui", "legacy");
  location.replace(callback.href);
  return true;
}

function googleError(reason: unknown, lang: "vi" | "en") {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  switch (reason instanceof Error ? reason.message : "") {
    case "google_cancelled":
      return t("Bạn đã hủy đăng nhập Google.", "You cancelled Google sign-in.");
    case "google_expired":
      return t("Phiên đăng nhập đã hết hạn. Vui lòng bắt đầu lại.", "Your sign-in expired. Please start again.");
    case "403":
      return t("Tài khoản này chưa đăng nhập được qua Google. Hãy thử phương thức bạn đã đăng ký.",
        "This account cannot sign in with Google yet. Try the method you registered with.");
    case "404":
      return t("Chưa tìm thấy tài khoản tương ứng.", "No matching account was found.");
    case "205": case "206": case "406": case "additional":
      return t("Tài khoản cần hoàn tất một bước khác. Hãy liên hệ quản trị OpenVietGIS.",
        "This account needs another step. Contact your OpenVietGIS administrator.");
    case "429":
      return t("Bạn vừa thử nhiều lần. Vui lòng thử lại sau.", "Too many attempts. Please try again later.");
    default:
      return t("Chưa hoàn tất đăng nhập Google. Vui lòng thử lại.", "Google sign-in could not be completed. Please try again.");
  }
}

export function GoogleReturn({lang}: {lang: "vi" | "en"}) {
  const [flow] = useState(googleReturnFlow);
  const [mfa, setMfa] = useState<LoginMfa | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;

  useEffect(() => {
    const task = new AbortController();
    // A callback can be consumed only once. Wait for the first committed effect.
    queueMicrotask(() => {
      if (task.signal.aborted) return;
      if (operatorCallback()) return;
      void finishGoogleSignIn(task.signal).then(challenge => {
        if (task.signal.aborted) return;
        if (challenge) setMfa(challenge);
        else if (flow?.channelName) finishGooglePopup(flow.channelName, "success");
        else window.location.replace(flow?.kind === "link" ? "/" : "/workbench");
      }).catch(reason => {
        if (task.signal.aborted) return;
        const code = reason instanceof Error ? reason.message : "google_failed";
        if (flow?.channelName) finishGooglePopup(flow.channelName, code);
        setFailure(reason);
      });
    });
    return () => task.abort();
  }, [flow]);

  const goBack = () => flow?.channelName ? finishGooglePopup(flow.channelName, "google_cancelled") : window.location.replace("/login");
  const title = flow?.kind === "link" ? t("Liên kết Google", "Link Google") : t("Đăng nhập Google", "Google sign-in");
  return <Modal visible title={title} footer={null} onCancel={goBack}
    className="ovg-account-dialog" wrapClassName="ovg-account-wrap" focusLock escToExit>
    <img className="ovg-account-mark" src={brandMark} width="44" height="44" alt="OpenVietGIS" />
    {mfa ? <AccountVerification mfa={mfa} lang={lang}
      onVerified={() => flow?.channelName ? finishGooglePopup(flow.channelName, "success") : window.location.replace(flow?.kind === "link" ? "/" : "/workbench")} onCancel={goBack} /> :
      <div className="ovg-account-form">
        {failure == null ? <p role="status">{t("Đang xác minh đăng nhập…", "Verifying sign-in…")}</p> :
          <>
            <p role="alert">{googleError(failure, lang)}</p>
            <Button onClick={goBack}>{t("Quay lại đăng nhập", "Back to sign-in")}</Button>
          </>}
      </div>}
  </Modal>;
}
