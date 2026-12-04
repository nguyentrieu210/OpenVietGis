import {useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {acceptInvitation} from "../../../../../packages/client-sdk/src/invitations";
import {clearInvitation, readInvitation} from "../../../../web-next/src/InviteFlow";
import {nativeConsentProfiles, type NativeConsent} from "../../../../web-next/src/native-consent";
import {workspaceClient} from "../../project-data";
import {openPath, projectPath} from "../../workspace-route";
import {grantForActor, nativeGrantRouteAvailable} from "./native-handoff";
import {useActorClient} from "./scoped-client";
import "./panels.css";

type Props = {accountId: string; lang: "vi" | "en"};

export function InvitationEntry({accountId, lang, switchAccount}: Props & {switchAccount: () => Promise<unknown>}) {
  const [parent] = useState(workspaceClient);
  const client = useActorClient(parent, accountId);
  const [invite] = useState(readInvitation);
  const [status, setStatus] = useState<"checking" | "eligible" | "mismatch" | "invalid" | "unknown">("checking");
  const [refresh, setRefresh] = useState(0);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false), flight = useRef(false);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => {
    if (!invite) { setStatus("invalid"); return; }
    if (!client) return;
    const controller = new AbortController();
    setStatus("checking");
    void client.request<{status: string}>("/invitations/check", {
      method: "POST", body: JSON.stringify(invite), signal: controller.signal,
    }).then(({status: result}) => {
      if (!controller.signal.aborted) setStatus(result === "eligible" || result === "mismatch" ? result : "invalid");
    }).catch(() => { if (!controller.signal.aborted) setStatus("unknown"); });
    return () => controller.abort();
  }, [client, invite, refresh]);

  async function accept() {
    if (!invite || !client || flight.current || status !== "eligible") return;
    flight.current = true; setBusy(true);
    try {
      const pending = readInvitation();
      if (pending?.invitation_id !== invite.invitation_id || pending.secret !== invite.secret ||
          pending.organization_id !== invite.organization_id) { setStatus("invalid"); return; }
      const result = await acceptInvitation(client, invite);
      if (!mounted.current) return;
      if (result.membership.organization_id !== invite.organization_id || result.membership.user_id !== accountId ||
          (result.grant && result.grant.organization_id !== invite.organization_id)) throw Error("INVITATION_SCOPE");
      clearInvitation();
      openPath(result.grant?.project_id ? projectPath(invite.organization_id, result.grant.project_id) : "/workbench", true);
    } catch { if (mounted.current) setStatus("unknown"); }
    finally { flight.current = false; if (mounted.current) setBusy(false); }
  }
  return <main className="ovg-handoff">
    <h1>{t("Lời mời tham gia", "Organization invitation")}</h1>
    {invite && <p>{t("Tổ chức", "Organization")} {invite.organization_id} · {t("Tài khoản", "Account")} {accountId}</p>}
    {status === "checking" && <p role="status">{t("Đang kiểm tra lời mời…", "Checking invitation…")}</p>}
    {status === "eligible" && <Button type="primary" loading={busy} onClick={() => void accept()}>{t("Chấp nhận lời mời", "Accept invitation")}</Button>}
    {status === "mismatch" && <><p role="alert">{t("Email của tài khoản này khác email được mời.", "This invitation belongs to a different email address.")}</p>
      <Button onClick={() => void switchAccount()}>{t("Đổi tài khoản", "Switch account")}</Button></>}
    {status === "invalid" && <p role="alert">{t("Lời mời đã hết hạn hoặc không còn hiệu lực. Hãy mở lại thư mời mới nhất.", "The invitation is invalid or expired. Open your latest invitation email.")}</p>}
    {status === "unknown" && <><p role="alert">{t("Chưa xác nhận được kết quả. Kiểm tra lại lời mời và quyền hiện tại.", "Outcome unconfirmed. Check the invitation and your current access.")}</p>
      <Button onClick={() => setRefresh(n => n + 1)}>{t("Kiểm tra lại", "Check again")}</Button></>}
    <Button disabled={busy} onClick={() => { clearInvitation(); openPath("/workbench", true); }}>{t("Về không gian làm việc", "Back to workspace")}</Button>
  </main>;
}

export function NativeEntry({request, accountId, lang}: Props & {request: NativeConsent}) {
  const [client] = useState(workspaceClient);
  const [callback, setCallback] = useState<Awaited<ReturnType<typeof grantForActor>> | null>(null);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [registered, setRegistered] = useState<boolean | null>(null);
  const issued = useRef(false);
  const lifetime = useRef<AbortController | null>(null);
  const profile = nativeConsentProfiles[request.target];
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  useEffect(() => {
    const active = new AbortController();
    lifetime.current = active;
    void nativeGrantRouteAvailable(request.target, active.signal).then(available => {
      if (!active.signal.aborted) setRegistered(available);
    }).catch(() => { if (!active.signal.aborted) setRegistered(false); });
    return () => active.abort();
  }, [request.target]);
  useEffect(() => {
    if (!callback) return;
    const timer = window.setTimeout(() => { setCallback(null); setMessage("expired"); }, Math.max(0, callback.expires - Date.now()));
    return () => window.clearTimeout(timer);
  }, [callback]);
  async function grant() {
    const signal = lifetime.current?.signal;
    if (!registered || issued.current || !signal || signal.aborted || location.protocol !== "https:" ||
        !window.isSecureContext || window.top !== window.self) return;
    issued.current = true; setBusy(true);
    try {
      const next = await grantForActor(client, accountId, request, location.origin, signal);
      if (!signal.aborted) setCallback(next);
    } catch { if (!signal.aborted) setMessage("unconfirmed"); }
    finally { if (!signal.aborted) setBusy(false); }
  }
  return <main className="ovg-handoff">
    <h1>{t("Cấp quyền cho", "Authorize")} OpenVietGIS {profile.name}</h1>
    <p>{t("Thiết bị", "Device")} {request.device}<br/>{t("Tài khoản", "Account")} {accountId}</p>
    <p>{t("Chỉ tiếp tục nếu bạn vừa yêu cầu đăng nhập trên thiết bị này.", "Continue only if you started sign-in on this device.")}</p>
    {registered === null && <p role="status">{t("Đang kiểm tra hỗ trợ từ máy chủ…", "Checking server support…")}</p>}
    {registered === false && <p role="status">{t("Máy chủ chưa xác nhận hỗ trợ cấp mã cho ứng dụng này.", "This server has not confirmed grant support for this application.")}</p>}
    <Button type="primary" loading={busy} disabled={!registered || issued.current} onClick={() => void grant()}>{t("Cấp mã một lần", "Grant one-time code")}</Button>
    {callback && <a href={callback.url} rel="noreferrer" referrerPolicy="no-referrer" onClick={event => {
      if (Date.now() >= callback.expires) { event.preventDefault(); setCallback(null); setMessage("expired"); }
    }}>{t("Quay lại ứng dụng", "Return to application")} {profile.name}</a>}
    {message && <p role="alert">{message === "expired" ? t("Mã đã hết hạn. Mở lại từ ứng dụng.", "Code expired. Restart from the application.") :
      t("Máy chủ chưa xác nhận cấp mã hoặc chưa bật tính năng. Hãy bắt đầu lại từ ứng dụng.", "Grant unconfirmed or unavailable on this server. Restart from the application.")}</p>}
    <a href="/workbench">{t("Về không gian làm việc", "Back to workspace")}</a>
  </main>;
}
