import {useEffect, useRef, useState} from "react";
import {Button, Input, Spin} from "@openvietgis/ui-react/arco";
import {Brand} from "./Brand";
import {
  changePassword, createRecoveryPasskey, openRecovery, recoveryLink, verifyRecoveryPasskey
} from "./recovery-api";
import "./recovery.css";

export function isRecoveryPath(pathname: string) {
  return recoveryLink(pathname) !== null;
}

type Lang = "vi" | "en";

export function RecoveryPage({lang}: {lang: Lang}) {
  const [link] = useState(() => recoveryLink(location.pathname));
  const [onboarding] = useState(() => new URLSearchParams(location.search).get("type")?.startsWith("new_user") ?? false);
  const [session, setSession] = useState<Awaited<ReturnType<typeof openRecovery>>>();
  const [state, setState] = useState<"loading" | "ready" | "invalid" | "error" | "saved">("loading");
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const [passkeyName, setPasskeyName] = useState("");
  const [passkeyRequired, setPasskeyRequired] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const pending = useRef<AbortController | null>(null);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const title = onboarding ? t("Xác minh tài khoản", "Verify your account") : t("Đặt lại mật khẩu", "Reset your password");
  const canUsePasskeys = typeof PublicKeyCredential !== "undefined" &&
    typeof PublicKeyCredential.parseCreationOptionsFromJSON === "function" &&
    typeof PublicKeyCredential.parseRequestOptionsFromJSON === "function";

  useEffect(() => { document.title = `${title} | OpenVietGIS`; }, [title]);

  useEffect(() => {
    if (!link) return;
    const controller = new AbortController();
    // The upstream issues one reset cookie per GET, so skip Strict Mode's discarded effect.
    const load = window.setTimeout(() => {
      void openRecovery(link, controller.signal).then(value => {
        if (!controller.signal.aborted) {
          setSession(value);
          setState("ready");
        }
      }).catch(reason => {
        if (!controller.signal.aborted) {
          const code = reason instanceof Error ? reason.message : "";
          setState(["400", "401", "403", "404", "410"].includes(code) ? "invalid" : "error");
        }
      });
    }, 0);
    return () => {
      window.clearTimeout(load);
      controller.abort();
      pending.current?.abort();
    };
  }, [link]);

  function saved() {
    setPassword("");
    setConfirmation("");
    setSession(undefined);
    history.replaceState(null, "", "/login");
    setState("saved");
  }

  async function submit(method: "password" | "passkey") {
    if (!session || pending.current) return;
    if (method === "password" && password !== confirmation) {
      setError(t("Hai mật khẩu chưa khớp.", "The passwords do not match."));
      return;
    }
    const controller = new AbortController();
    pending.current = controller;
    setBusy(true);
    setError("");
    try {
      if (method === "passkey") {
        await createRecoveryPasskey(session, passkeyName.trim(), controller.signal);
      } else {
        const code = passkeyRequired ? await verifyRecoveryPasskey(session, controller.signal) : undefined;
        const result = await changePassword(session, password, controller.signal, code);
        if (result === "passkey_required") {
          setPasskeyRequired(true);
          return;
        }
      }
      if (!controller.signal.aborted) saved();
    } catch (reason) {
      if (controller.signal.aborted) return;
      const code = reason instanceof Error ? reason.message : "";
      if (["401", "403", "404", "410"].includes(code) && method === "password" && !passkeyRequired) {
        setState("invalid");
      } else if (code === "429") {
        setError(t("Bạn vừa thử nhiều lần. Vui lòng thử lại sau.", "Too many attempts. Please try again later."));
      } else if (method === "passkey" || passkeyRequired) {
        setError(t("Chưa xác nhận được passkey. Kiểm tra thiết bị và thử lại.", "The passkey could not be verified. Check your device and try again."));
      } else if (code === "400") {
        setError(t("Mật khẩu chưa đáp ứng yêu cầu hoặc đã dùng gần đây.", "The password does not meet the requirements or has been used recently."));
      } else {
        setError(t("Chưa lưu được mật khẩu. Vui lòng thử lại.", "Could not save your password. Please try again."));
      }
    } finally {
      pending.current = null;
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  const rules = session && [
    [session.policy.include_lower_case, t("chữ thường", "lowercase letters")],
    [session.policy.include_upper_case, t("chữ hoa", "uppercase letters")],
    [session.policy.include_digits, t("chữ số", "digits")],
    [session.policy.include_special, t("ký tự đặc biệt", "special characters")]
  ].filter(([count]) => !!count).map(([count, label]) => `${count} ${label}`);

  return <main className="ovg-recovery">
    <section className="ovg-recovery-card" aria-labelledby="recovery-title">
      <Brand />
      <h1 id="recovery-title">{title}</h1>
      {state === "loading" && <p role="status"><Spin size={16} /> {t("Đang kiểm tra liên kết…", "Checking your link…")}</p>}
      {state === "invalid" && <p role="alert">{t("Liên kết đã hết hạn hoặc đã được sử dụng. Hãy yêu cầu liên kết mới từ trang đăng nhập.", "This link has expired or has already been used. Request a new link from the sign-in page.")}</p>}
      {state === "error" && <p role="alert">{t("Chưa kiểm tra được liên kết. Tải lại trang để thử lại.", "Could not check the link. Reload the page to try again.")}</p>}
      {state === "saved" && <p role="status">{t("Đã lưu thông tin đăng nhập. Bạn có thể đăng nhập vào OpenVietGIS.", "Your sign-in details are saved. You can now sign in to OpenVietGIS.")}</p>}
      {state === "ready" && session && <>
        {passkeyRequired && <p role="status">{t("Tài khoản này cần xác nhận bằng passkey trước khi đổi mật khẩu.", "This account requires passkey verification to change the password.")}</p>}
        {passkeyRequired && !canUsePasskeys && <p role="alert">{t("Hãy mở liên kết trên trình duyệt hoặc thiết bị hỗ trợ passkey.", "Open the link on a browser or device that supports passkeys.")}</p>}
        <form className="ovg-recovery-form" onSubmit={event => {event.preventDefault(); void submit("password");}}>
          <p id="recovery-policy">{session.policy.length_min}–{session.policy.length_max} {t("ký tự", "characters")}{rules?.length ? ` · ${rules.join(", ")}` : ""}</p>
          <label>{t("Mật khẩu mới", "New password")}
            <Input.Password name="new-password" autoComplete="new-password" value={password} onChange={setPassword}
              aria-describedby="recovery-policy" required minLength={session.policy.length_min} maxLength={session.policy.length_max} disabled={busy} />
          </label>
          <label>{t("Xác nhận mật khẩu", "Confirm password")}
            <Input.Password name="confirm-password" autoComplete="new-password" value={confirmation} onChange={setConfirmation}
              required maxLength={session.policy.length_max} disabled={busy} />
          </label>
          <Button type="primary" size="large" htmlType="submit" disabled={busy || (passkeyRequired && !canUsePasskeys)}>
            {passkeyRequired ? t("Xác nhận passkey và lưu", "Verify passkey and save") : t("Lưu mật khẩu", "Save password")}
          </Button>
        </form>
        {onboarding && canUsePasskeys && <form className="ovg-recovery-form ovg-recovery-passkey" onSubmit={event => {event.preventDefault(); void submit("passkey");}}>
          <label>{t("Tên passkey", "Passkey name")}
            <Input name="passkey-name" value={passkeyName} onChange={setPasskeyName} required maxLength={32} disabled={busy}/>
          </label>
          <Button size="large" htmlType="submit" disabled={busy || !passkeyName.trim()}>{t("Thiết lập bằng passkey", "Set up with a passkey")}</Button>
        </form>}
        {error && <p role="alert">{error}</p>}
      </>}
      <a className="ovg-recovery-return" href="/login">{state === "saved" ? t("Đăng nhập", "Sign in") : t("Quay lại đăng nhập", "Back to sign in")}</a>
    </section>
  </main>;
}
