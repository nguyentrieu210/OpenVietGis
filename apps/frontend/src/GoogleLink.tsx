import {useEffect, useRef, useState} from "react";
import {Button, Modal} from "@openvietgis/ui-react/arco";
import {googleLinkAccount, googleProvider, linkGoogle} from "./account-api";
import {googleInPopup} from "./google-popup";
import "./account-dialog.css";

export function GoogleLink({lang, disabled, className, onDialogChange}: {lang: "vi" | "en"; disabled: boolean; className?: string; onDialogChange?: (open: boolean) => void}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [visible, setVisible] = useState(false);
  const [ready, setReady] = useState<{providerId: string; email: string} | null>(null);
  const [status, setStatus] = useState("loading");
  const [failure, setFailure] = useState("");
  const task = useRef<AbortController | null>(null);
  useEffect(() => () => task.current?.abort(), []);

  function close() {
    task.current?.abort();
    task.current = null;
    setVisible(false);
  }

  async function open() {
    const request = new AbortController();
    task.current = request;
    setReady(null);
    setFailure("");
    setStatus("loading");
    onDialogChange?.(true);
    setVisible(true);
    try {
      const [providerId, account] = await Promise.all([
        googleProvider(request.signal), googleLinkAccount(request.signal)
      ]);
      if (request.signal.aborted) return;
      if (!providerId) setStatus("unavailable");
      else if (account.provider === providerId) setStatus("linked");
      else if (account.provider || !["password", "passkey"].includes(account.accountType)) setStatus("ineligible");
      else {
        setReady({providerId, email: account.email});
        setStatus("ready");
      }
    } catch {
      if (!request.signal.aborted) setStatus("session");
    } finally {
      if (task.current === request) task.current = null;
    }
  }

  async function connect() {
    if (task.current || !ready) return;
    const request = new AbortController();
    task.current = request;
    setStatus("opening");
    setFailure("");
    try {
      await googleInPopup((popup, channelName) => linkGoogle(ready.providerId, popup, channelName, request.signal), request.signal);
      if (!request.signal.aborted) setStatus("linked");
    } catch (reason) {
      if (request.signal.aborted) return;
      setStatus("ready");
      setFailure(reason instanceof Error ? reason.message : "google_failed");
    } finally {
      if (task.current === request) task.current = null;
    }
  }

  const sessionMessage = t("Hãy đăng xuất rồi đăng nhập lại bằng tài khoản OpenVietGIS của bạn.", "Sign out, then sign in again with your OpenVietGIS account.");
  const errorMessage = failure === "popup_blocked" ? t("Hãy cho phép cửa sổ bật lên để tiếp tục.", "Allow pop-ups to continue.") :
    failure === "google_cancelled" ? t("Bạn đã hủy liên kết Google.", "You cancelled Google linking.") :
    failure === "google_link_session" || failure === "401" ? sessionMessage :
      t("Chưa liên kết được. Hãy chọn tài khoản Google có cùng email và thử lại.", "Could not link Google. Select the Google account with the same email and try again.");
  const title = t("Liên kết Google", "Link Google");

  return <>
    <Button type="text" className={className} disabled={disabled} onClick={() => void open()}>{title}</Button>
    <Modal visible={visible} title={title} footer={null} onCancel={close} afterClose={() => onDialogChange?.(false)}
      className="ovg-account-dialog" wrapClassName="ovg-account-wrap" focusLock escToExit>
      <div className="ovg-account-form">
        {status === "loading" && <p role="status">{t("Đang kiểm tra tài khoản…", "Checking your account…")}</p>}
        {status === "session" && <p role="alert">{sessionMessage}</p>}
        {status === "unavailable" && <p role="alert">{t("Google hiện chưa khả dụng.", "Google is currently unavailable.")}</p>}
        {status === "ineligible" && <p role="alert">{t("Tài khoản này chưa thể liên kết Google.", "This account cannot link Google.")}</p>}
        {status === "linked" && <p role="status">{t("Google đã được liên kết. Bạn có thể dùng Google hoặc phương thức cũ để đăng nhập.", "Google is linked. You can sign in with Google or your existing method.")}</p>}
        {ready && (status === "ready" || status === "opening") && <>
          <p>{t("Chọn tài khoản Google có cùng email", "Choose the Google account with this email")} <strong>{ready.email}</strong>.</p>
          {failure && <p role="alert">{errorMessage}</p>}
          <Button type="primary" loading={status === "opening"} onClick={() => void connect()}>{t("Tiếp tục với Google", "Continue with Google")}</Button>
        </>}
        <Button onClick={close}>{status === "opening" ? t("Hủy liên kết", "Cancel linking") : t("Đóng", "Close")}</Button>
      </div>
    </Modal>
  </>;
}
