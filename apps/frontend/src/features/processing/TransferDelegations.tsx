import {useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {listImportDelegations, revokeImportDelegation, type ImportDelegationRecord, type TransferJob} from "../../../../../packages/client-sdk/src/transfers";
import {validateDelegations} from "./TransferReceipt";
import type {TransferTools} from "./TransferPanel";

type Props = Pick<TransferTools,"client"|"org"|"pid"|"busy"|"run"|"t"> & {job:TransferJob};
export function TransferDelegations({client,org,pid,busy,run,t,job}:Props) {
  const [rows,setRows] = useState<ImportDelegationRecord[]|null>(null);
  const [selected,setSelected] = useState<ImportDelegationRecord|null>(null);
  async function records() {return validateDelegations(await listImportDelegations(client,org,pid,job.id),job,org,pid);}
  function inspect() {
    setRows(null); setSelected(null);
    run(true,async alive => {
      const result = await records();
      if (alive()) setRows(result);
    },true);
  }
  function revoke() {
    if (!selected) return;
    const id = selected.grant.grant_id;
    run(true,async alive => {
      // Re-read first, including after an ambiguous previous response. The server
      // binds this immutable ID to the job and records revocation idempotently.
      const before = await records();
      if (!alive()) return;
      const current = before.find(r => r.grant.grant_id === id);
      if (!current || current.grant.principal_id !== selected.grant.principal_id ||
        current.grant.credential_id !== selected.grant.credential_id) throw Error(t("Ủy quyền đã thay đổi.","Delegation changed."));
      if (!current.revoked_at) {
        const receipt = await revokeImportDelegation(client,org,pid,job.id,id);
        if (!alive()) return;
        if (receipt.grant_id !== id || receipt.execution_supported !== false || receipt.revoked !== true) throw Error(t("Chưa xác minh được biên nhận thu hồi.","Unverified revocation receipt."));
      }
      const result = await records();
      if (!alive()) return;
      if (!result.some(r => r.grant.grant_id === id && r.revoked_at)) throw Error(t("Chưa thấy biên nhận thu hồi.","Revocation not yet confirmed."));
      setRows(result); setSelected(null);
    },true);
  }
  return <div>
    <Button size="small" disabled={busy} onClick={inspect}>{t("Đọc ủy quyền đã chuẩn bị","Inspect staged delegations")}</Button>
    {rows && (rows.length ? <>
      <p>{t("Các bản ghi này chỉ lưu ý định ủy quyền. Chạy bằng dịch vụ chưa được hỗ trợ.","These staged records do not enable service execution.")}</p>
      <ul>{rows.map(r => <li key={r.grant.grant_id}><code>{r.grant.grant_id}</code> · {t("Principal","Principal")} {r.grant.principal_id}
        <br/>{t("Hiệu lực","Window")} · {new Date(r.grant.not_before).toLocaleString()} – {new Date(r.grant.expires_at).toLocaleString()}
        <br/>{t("Lần thử tối đa","Maximum attempt")} · {r.grant.max_attempt}
        {r.revoked_at ? <p>{t("Thu hồi lúc","Revoked at")} {new Date(r.revoked_at).toLocaleString()}</p> :
          <Button size="mini" disabled={busy} onClick={() => setSelected(r)}>{t("Duyệt thu hồi","Review revocation")}</Button>}
      </li>)}</ul>
    </> : <p>{t("Chưa có ủy quyền đã chuẩn bị.","No staged delegations.")}</p>)}
    {selected && <div><p>{t("Thu hồi bản ghi","Revoke record")} {selected.grant.grant_id} · {t("Tác vụ","Job")} {job.id}</p>
      <Button size="small" disabled={busy} onClick={revoke}>{t("Xác nhận thu hồi","Confirm revocation")}</Button>
      <Button size="small" disabled={busy} onClick={() => setSelected(null)}>{t("Bỏ qua","Dismiss")}</Button></div>}
  </div>;
}
