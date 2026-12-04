import {useEffect, useState} from "react";
import {listMyOrganizations, listProjects, workspaceClient, type MyOrganization, type Project} from "../../../project-data";
import {isCurrentRequest, type QgisHandoffRequest} from "./handoff-protocol";
import {QgisBindings} from "./Qgis";
import {translate, useConnectorRequest} from "./scope";
import {useActorClient} from "../scoped-client";
import type {ApiClient} from "../../../../../../packages/client-sdk/src/http";

type Props = {lang: "vi" | "en"; accountId: string; request: QgisHandoffRequest | null};

export function QgisHandoff(props: Props) {
  const [parent] = useState(workspaceClient);
  const client = useActorClient(parent, props.accountId);
  if (!client) return <p role="status">{translate(props.lang)("Đang kiểm tra phiên…", "Checking session…")}</p>;
  return <Handoff key={JSON.stringify([props.accountId, props.request?.state])} {...props} client={client}/>;
}

function Handoff({lang, accountId, request, client}: Props & {client: ApiClient}) {
  const [organizations, setOrganizations] = useState<MyOrganization[]>([]);
  const [org, setOrg] = useState("");
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState("");
  const [expired, setExpired] = useState(!isCurrentRequest(request));
  const t = translate(lang);
  const {run, pending, error} = useConnectorRequest(client, accountId, lang);
  useEffect(() => {
    if (!isCurrentRequest(request)) { setExpired(true); return; }
    const timer = window.setTimeout(() => setExpired(true), Math.max(0, request.expires - Date.now()));
    return () => window.clearTimeout(timer);
  }, [request]);
  useEffect(() => {
    if (!request || expired) return;
    if (!org) void run(async (api, signal) => {
      const rows = await listMyOrganizations(api); signal.throwIfAborted();
      setOrganizations(rows.filter(row => !row.status || row.status === "active"));
    });
    else void run(async (api, signal) => {
      const rows = await listProjects(api, org); signal.throwIfAborted();
      setProjects(rows.filter(row => row.organization_id === org && row.status === "active"));
    });
  }, [run, org, request, expired]);
  const project = projects.find(row => row.id === projectId && row.organization_id === org);
  return <main className="ovg-connector ovg-connector-handoff">
    <h1>{t("Kết nối với QGIS Desktop", "Connect to QGIS Desktop")}</h1>
    {expired || !request ? <p role="alert">{t("Yêu cầu không hợp lệ hoặc đã hết hạn. Mở kết nối từ plugin QGIS trên máy này.", "Invalid or expired request. Start the connection from the QGIS plugin on this device.")}</p> :
      <><p>{t("Chỉ cấp quyền nếu bạn vừa mở kết nối từ QGIS trên máy này.", "Authorize only if you just initiated this connection in QGIS on this device.")}</p>
        <p>{t("Tài khoản", "Account")} <code>{accountId}</code></p>
        <label>{t("Tổ chức", "Organization")}<select value={org} onChange={e => {
          setOrg(e.target.value); setProjects([]); setProjectId("");
        }}><option value="">{t("Chọn tổ chức", "Select organization")}</option>
          {organizations.map(row => <option key={row.id} value={row.id}>{row.name}</option>)}</select></label>
        <label>{t("Dự án", "Project")}<select value={projectId} disabled={pending || !org} onChange={e => setProjectId(e.target.value)}>
          <option value="">{t("Chọn dự án", "Select project")}</option>
          {projects.map(row => <option key={row.id} value={row.id}>{row.name}</option>)}</select></label>
        {pending && <p role="status">{t("Đang đọc danh mục…", "Loading…")}</p>}
        {error && <p role="alert">{error}</p>}
        {project && <QgisBindings key={org + "/" + project.id} {...{client, accountId, lang, project}} handoff={request}/>}
      </>}
  </main>;
}
