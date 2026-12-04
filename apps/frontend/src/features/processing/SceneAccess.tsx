import {useEffect, useState, type ReactNode} from "react";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {subscribeProjectAccessInvalidation} from "../../../../web-next/src/project-access-sync";
import {loadProcessingAccess} from "./processing-access";

type Props = Pick<WorkbenchFeatureContext, "client" | "project" | "accountId" | "lang"> & {
  children: (path: string, canEdit: boolean, expire: () => void) => ReactNode;
};

export function SceneAccess(props: Props) {
  const {accountId, project} = props;
  return <ScopedAccess key={JSON.stringify([accountId, project.organization_id, project.id])} {...props}/>;
}

function ScopedAccess({client, accountId, project, lang, children}: Props) {
  const org = project.organization_id, pid = project.id;
  const [permission, setPermission] = useState<"loading" | "denied" | "read" | "edit">("loading");
  const [revision, setRevision] = useState(0);
  const recheck = () => {setPermission("loading"); setRevision(n => n + 1);};
  useEffect(() => {
    let active = true;
    void loadProcessingAccess(client, org, pid, accountId).then(access => {
      if (active) setPermission(access.unrestricted && access.canRead ? access.canEdit ? "edit" : "read" : "denied");
    }).catch(() => {if (active) setPermission("denied");});
    const unsubscribe = subscribeProjectAccessInvalidation(scope => {
      if (scope.account === accountId && scope.org === org && scope.project === pid) recheck();
    });
    return () => {active = false; unsubscribe();};
  }, [client, org, pid, accountId, revision]);
  if (permission === "loading") return <p role="status">{lang === "vi" ? "Đang kiểm tra quyền dự án…" : "Checking project access…"}</p>;
  if (permission === "denied") return <div><p role="alert">{lang === "vi" ? "Cần quyền đọc toàn dự án cho CAD và 3D." : "CAD and 3D require unrestricted project read access."}</p>
    <button onClick={recheck}>{lang === "vi" ? "Kiểm tra lại" : "Check again"}</button></div>;
  return children(projectApiPath(org, pid), permission === "edit" && project.status === "active", () => setPermission("denied"));
}
