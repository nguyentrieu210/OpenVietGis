import { useEffect, useRef, useState } from "react";
import {
  ApiError,
  createResourceGrant,
  createServicePrincipal,
  issueServiceCredential,
  listResourceGrants,
  listServiceCredentials,
  listServicePrincipals,
  listSpatialLayers,
  loadCsrfToken,
  projectApiPath,
  revokeServiceCredential,
  type ApiClient,
  type ServiceCredentialIssued,
  type ServiceCredentialMetadata,
  type ServicePrincipal,
  type SpatialLayer
} from "@openvietgis/client-sdk";

interface Props {
  client: ApiClient;
  org: string;
  projectId: string;
}

/** SPEC 090: the server publishes at most this many layers per project. */
const MAX_PUBLISHED = 200;
const LAYER_PAGES = 10;

async function describe(error: unknown): Promise<string> {
  if (error instanceof ApiError) {
    if (error.status === 403) return "Bạn không có quyền thực hiện thao tác này.";
    const payload = await error.readPayload();
    return payload.detail ?? payload.message ?? `Máy chủ từ chối (HTTP ${error.status}).`;
  }
  return error instanceof Error ? error.message : String(error);
}

async function loadLayers(client: ApiClient, org: string, projectId: string): Promise<SpatialLayer[]> {
  const layers: SpatialLayer[] = [];
  let after: string | undefined;
  for (let page = 0; page < LAYER_PAGES; page++) {
    const list = await listSpatialLayers(client, org, projectId, { limit: 100, after_id: after });
    layers.push(...list.items.filter((layer) => layer.lifecycle === "active"));
    if (!list.next_after_id) break;
    after = list.next_after_id;
  }
  return layers;
}

function CopyField({ label, value }: { label: string; value: string }) {
  const [status, setStatus] = useState("");
  const timer = useRef<number | undefined>(undefined);
  const copy = async () => {
    window.clearTimeout(timer.current);
    try {
      await navigator.clipboard.writeText(value);
      setStatus("Đã sao chép");
    } catch {
      setStatus("Không sao chép được");
    }
    timer.current = window.setTimeout(() => setStatus(""), 2000);
  };
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <div className="ogc-copy-field">
      <span className="ogc-copy-label">{label}</span>
      <code>{value}</code>
      <button type="button" onClick={() => void copy()} aria-label={`Sao chép ${label}`}>
        Sao chép
      </button>
      <span className="ogc-copy-status" role="status">{status}</span>
    </div>
  );
}

export function OgcPublishing({ client, org, projectId }: Props) {
  const base = projectApiPath(org, projectId) + "/ogc";
  const serviceUrl = (path: string) => new URL(client.url(base + path), window.location.href).href;

  const [layers, setLayers] = useState<SpatialLayer[]>([]);
  const [published, setPublished] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(true);
  const [busyLayer, setBusyLayer] = useState<string | null>(null);
  const [error, setError] = useState("");

  const principalName = `OGC · ${projectId}`;
  const [principal, setPrincipal] = useState<ServicePrincipal | null>(null);
  const [credentials, setCredentials] = useState<ServiceCredentialMetadata[]>([]);
  const [tokenAccess, setTokenAccess] = useState<"loading" | "ok" | "denied">("loading");
  const [tokenName, setTokenName] = useState("QGIS");
  const [expiryDays, setExpiryDays] = useState("90");
  const [issued, setIssued] = useState<ServiceCredentialIssued | null>(null);
  const [tokenBusy, setTokenBusy] = useState(false);
  const [tokenError, setTokenError] = useState("");

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setError("");
    setIssued(null);
    Promise.all([
      loadLayers(client, org, projectId),
      client.request<{ layer_ids: string[] }>(base + "/publications")
    ])
      .then(([items, publications]) => {
        if (!alive) return;
        setLayers(items);
        setPublished(new Set(publications.layer_ids));
      })
      .catch(async (reason) => { if (alive) setError(await describe(reason)); })
      .finally(() => { if (alive) setLoading(false); });

    setTokenAccess("loading");
    listServicePrincipals(client, org)
      .then(async (principals) => {
        const found = principals.find((p) => p.name === principalName && p.status === "active") ?? null;
        const list = found ? await listServiceCredentials(client, org, found.id) : [];
        if (!alive) return;
        setPrincipal(found);
        setCredentials(list.filter((c) => !c.revoked_at));
        setTokenAccess("ok");
      })
      .catch(() => { if (alive) setTokenAccess("denied"); });
    return () => { alive = false; };
  }, [client, org, projectId, base, principalName]);

  const toggle = async (layer: SpatialLayer, next: boolean) => {
    setBusyLayer(layer.id);
    setError("");
    try {
      await loadCsrfToken(client);
      await client.requestWithoutBody(`${base}/publications/${encodeURIComponent(layer.id)}`, {
        method: "PUT",
        body: JSON.stringify({ published: next })
      });
      setPublished((current) => {
        const copy = new Set(current);
        if (next) copy.add(layer.id); else copy.delete(layer.id);
        return copy;
      });
    } catch (reason) {
      setError(await describe(reason));
    } finally {
      setBusyLayer(null);
    }
  };

  /**
   * One principal per project with a viewer grant. Each token has an empty permission ceiling:
   * the server accepts it on the OGC endpoints only (published layers), never on the REST API.
   */
  const issue = async () => {
    setTokenBusy(true);
    setTokenError("");
    setIssued(null);
    try {
      await loadCsrfToken(client);
      const owner = principal ?? await createServicePrincipal(client, org, {
        name: principalName,
        description: "Truy cập chỉ đọc dịch vụ OGC (WMS, WFS, OGC API) của một dự án."
      });
      setPrincipal(owner);
      const grants = await listResourceGrants(client, org);
      const granted = grants.some((g) => g.subject_kind === "service_principal" && g.subject_id === owner.id &&
        g.scope_kind === "project" && g.project_id === projectId && !g.revoked_at);
      if (!granted) {
        await createResourceGrant(client, org, {
          subject_kind: "service_principal",
          subject_id: owner.id,
          scope_kind: "project",
          project_id: projectId,
          role: "viewer"
        });
      }
      const days = Number(expiryDays);
      const credential = await issueServiceCredential(client, org, owner.id, {
        name: tokenName.trim() || "OGC",
        permission_ceiling: [],
        expires_at: days > 0 ? new Date(Date.now() + days * 86_400_000).toISOString() : null
      });
      setIssued(credential);
      setCredentials((await listServiceCredentials(client, org, owner.id)).filter((c) => !c.revoked_at));
    } catch (reason) {
      setTokenError(await describe(reason));
    } finally {
      setTokenBusy(false);
    }
  };

  const revoke = async (credential: ServiceCredentialMetadata) => {
    if (!principal) return;
    setTokenBusy(true);
    setTokenError("");
    try {
      await loadCsrfToken(client);
      await revokeServiceCredential(client, org, principal.id, credential.id);
      setCredentials((current) => current.filter((c) => c.id !== credential.id));
      if (issued?.id === credential.id) setIssued(null);
    } catch (reason) {
      setTokenError(await describe(reason));
    } finally {
      setTokenBusy(false);
    }
  };

  return (
    <section className="ogc-publishing" aria-label="Xuất bản dịch vụ OGC">
      <header>
        <h3>Xuất bản dịch vụ OGC</h3>
        <p className="live-note">
          Lớp đã bật được phục vụ qua OGC API - Features, WFS 2.0 và WMS 1.3.0 cho QGIS, ArcGIS
          và đơn vị khác. Mọi yêu cầu cần mã truy cập; mã chỉ dùng được cho dịch vụ OGC và chỉ
          đọc các lớp đã xuất bản.
        </p>
      </header>

      <div className="ogc-urls">
        <CopyField label="OGC API - Features" value={serviceUrl("/features")} />
        <CopyField label="WFS 2.0" value={serviceUrl("/wfs")} />
        <CopyField label="WMS 1.3.0" value={serviceUrl("/wms")} />
        <p className="live-note">
          Gửi mã qua tiêu đề <code>Authorization: Bearer &lt;mã&gt;</code> (khuyến nghị) hoặc thêm
          <code>?access_token=&lt;mã&gt;</code> vào URL khi phần mềm không đặt được tiêu đề.
        </p>
      </div>

      <h4>Lớp được xuất bản ({published.size}/{MAX_PUBLISHED})</h4>
      {loading && <p role="status">Đang tải lớp dữ liệu…</p>}
      {error && <p className="error" role="alert">{error}</p>}
      {!loading && !layers.length && <p className="live-note">Dự án chưa có lớp dữ liệu hoạt động.</p>}
      {layers.length > 0 && (
        <div className="integration-table-wrap">
          <table className="integration-table">
            <thead>
              <tr>
                <th scope="col">Tên lớp</th>
                <th scope="col">Hình học</th>
                <th scope="col">Hệ tọa độ</th>
                <th scope="col">Xuất bản</th>
              </tr>
            </thead>
            <tbody>
              {layers.map((layer) => {
                const ready = layer.source.validation_state === "ready";
                const on = published.has(layer.id);
                return (
                  <tr key={layer.id}>
                    <th scope="row">{layer.name}</th>
                    <td>{layer.source.schema.geometry_family}</td>
                    <td>{layer.source.stored_crs ? `EPSG:${layer.source.stored_crs.code}` : "—"}</td>
                    <td>
                      <label className="ogc-switch">
                        <input
                          type="checkbox"
                          {...({ switch: "" } as object)}
                          checked={on}
                          disabled={busyLayer !== null}
                          onChange={(event) => void toggle(layer, event.target.checked)}
                        />
                        <span>{on ? "Đang xuất bản" : "Tắt"}{!ready && on ? " · chưa sẵn sàng" : ""}</span>
                      </label>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <h4>Mã truy cập</h4>
      {tokenAccess === "loading" && <p role="status">Đang kiểm tra quyền cấp mã…</p>}
      {tokenAccess === "denied" && (
        <p className="live-note">Chỉ quản trị tổ chức mới cấp hoặc thu hồi được mã truy cập dịch vụ.</p>
      )}
      {tokenAccess === "ok" && (
        <>
          <form
            className="ogc-token-form"
            onSubmit={(event) => { event.preventDefault(); void issue(); }}
          >
            <label>
              Tên mã
              <input value={tokenName} maxLength={120} onChange={(event) => setTokenName(event.target.value)} />
            </label>
            <label>
              Hết hạn sau
              <select value={expiryDays} onChange={(event) => setExpiryDays(event.target.value)}>
                <option value="30">30 ngày</option>
                <option value="90">90 ngày</option>
                <option value="365">365 ngày</option>
                <option value="0">Không hết hạn</option>
              </select>
            </label>
            <button type="submit" className="primary" disabled={tokenBusy}>
              {tokenBusy ? "Đang xử lý…" : "Tạo mã truy cập"}
            </button>
          </form>
          {issued && (
            <div className="ogc-issued" role="alert">
              <p>Mã chỉ hiển thị một lần. Lưu lại ngay; máy chủ chỉ giữ bản băm.</p>
              <CopyField label="Mã truy cập" value={issued.secret} />
            </div>
          )}
          {tokenError && <p className="error" role="alert">{tokenError}</p>}
          {credentials.length > 0 && (
            <ul className="ogc-credentials">
              {credentials.map((credential) => (
                <li key={credential.id}>
                  <span>
                    <b>{credential.name}</b> · <code>{credential.prefix}…</code>
                    {credential.expires_at ? ` · hết hạn ${new Date(credential.expires_at).toLocaleDateString("vi-VN")}` : ""}
                    {credential.last_used_at ? ` · dùng lần cuối ${new Date(credential.last_used_at).toLocaleString("vi-VN")}` : ""}
                  </span>
                  <button type="button" className="danger" disabled={tokenBusy} onClick={() => void revoke(credential)}>
                    Thu hồi
                  </button>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
