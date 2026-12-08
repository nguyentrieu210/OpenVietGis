import type { components } from "./generated/import-export";
import { ApiClient, ApiError, projectApiPath } from "./http";

export type TransferFormat = components["schemas"]["TransferFormat"];
export type TransferJobKind = components["schemas"]["JobKind"];
export type TransferJobStatus = components["schemas"]["JobStatus"];
export type ArtifactState = components["schemas"]["ArtifactState"];
export type SourceAsset = components["schemas"]["SourceAsset"];
export type ValidationFinding = components["schemas"]["ValidationFinding"];
export type InspectedField = components["schemas"]["InspectedField"];
export type InspectedMember = components["schemas"]["InspectedMember"];
export type ConversionDisclosure = components["schemas"]["ConversionDisclosure"];
export type ImportInspectionReport = components["schemas"]["ImportInspectionReport"];
export type ImportInspectionResponse = components["schemas"]["ImportInspectionResponse"];
export type ImportInspectInput = components["schemas"]["ImportInspectInput"];
export type ImportConfirmInput = components["schemas"]["ImportConfirmInput"];
export type ExportPreviewInput = components["schemas"]["ExportPreviewInput"];
export type ExportPreviewResponse = components["schemas"]["ExportPreviewResponse"];
export type ExportConfirmInput = components["schemas"]["ExportConfirmInput"];
export type DerivedArtifact = components["schemas"]["DerivedArtifact"];
export type TransferJob = components["schemas"]["TransferJob"];
export type TransferJobList = components["schemas"]["TransferJobList"];

export class TransferApiError extends ApiError {
  constructor(
    status: number,
    response: Response,
    public readonly code: string,
    public readonly detail: string
  ) {
    super(status, response);
    this.name = "TransferApiError";
  }
}

function projectBase(organizationId: string, projectId: string): string {
  return projectApiPath(organizationId, projectId);
}

async function wrapTransfer<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (error instanceof ApiError) {
      const payload = await error.readPayload();
      const code = payload.code ?? "TRANSFER_ERROR";
      const detail = payload.message ?? payload.detail ?? error.message;
      throw new TransferApiError(error.status, error.response, code, detail);
    }
    throw error;
  }
}

export async function uploadImportAsset(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  file: Blob,
  filename: string
): Promise<ImportInspectionResponse> {
  const form = new FormData();
  form.append("file", file, filename);
  return wrapTransfer(() =>
    client.request<ImportInspectionResponse>(
      `${projectBase(organizationId, projectId)}/imports/upload`,
      { method: "POST", body: form }
    )
  );
}

export async function inspectImportAsset(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: ImportInspectInput
): Promise<ImportInspectionResponse> {
  return wrapTransfer(() =>
    client.request<ImportInspectionResponse>(
      `${projectBase(organizationId, projectId)}/imports/inspect`,
      { method: "POST", body: JSON.stringify(input) }
    )
  );
}

export async function confirmImport(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: ImportConfirmInput
): Promise<TransferJob> {
  return wrapTransfer(() =>
    client.request<TransferJob>(
      `${projectBase(organizationId, projectId)}/imports/confirm`,
      { method: "POST", body: JSON.stringify(input) }
    )
  );
}

export async function previewExport(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: ExportPreviewInput
): Promise<ExportPreviewResponse> {
  return wrapTransfer(() =>
    client.request<ExportPreviewResponse>(
      `${projectBase(organizationId, projectId)}/exports/preview`,
      { method: "POST", body: JSON.stringify(input) }
    )
  );
}

export async function confirmExport(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: ExportConfirmInput
): Promise<TransferJob> {
  return wrapTransfer(() =>
    client.request<TransferJob>(
      `${projectBase(organizationId, projectId)}/exports/confirm`,
      { method: "POST", body: JSON.stringify(input) }
    )
  );
}

export async function listTransferJobs(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  limit = 50,
  filter: "all" | "pending_imports" | "dispatchable_imports" = "all"
): Promise<TransferJobList> {
  return wrapTransfer(() =>
    client.request<TransferJobList>(
      `${projectBase(organizationId, projectId)}/jobs?limit=${encodeURIComponent(String(limit))}${filter!=="all"?"&filter="+encodeURIComponent(filter):""}`
    )
  );
}

export async function getTransferJob(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  jobId: string
): Promise<TransferJob> {
  return wrapTransfer(() =>
    client.request<TransferJob>(
      `${projectBase(organizationId, projectId)}/jobs/${encodeURIComponent(jobId)}`
    )
  );
}

export async function cancelTransferJob(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  jobId: string
): Promise<TransferJob> {
  return wrapTransfer(() =>
    client.request<TransferJob>(
      `${projectBase(organizationId, projectId)}/jobs/${encodeURIComponent(jobId)}/cancel`,
      { method: "POST" }
    )
  );
}

export async function retryTransferJob(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  jobId: string
): Promise<TransferJob> {
  return wrapTransfer(() =>
    client.request<TransferJob>(
      `${projectBase(organizationId, projectId)}/jobs/${encodeURIComponent(jobId)}/retry`,
      { method: "POST" }
    )
  );
}

export type RetryTransferPin = components["schemas"]["RetryTransferPin"];
/** Fail closed if server does not implement atomic reviewed-attempt checks. */
export async function retryPinnedTransferJob(
  client:ApiClient,organizationId:string,projectId:string,jobId:string,pin:RetryTransferPin
):Promise<TransferJob>{
  return wrapTransfer(()=>client.request<TransferJob>(
    `${projectBase(organizationId,projectId)}/jobs/${encodeURIComponent(jobId)}/retry-pinned`,
    {method:"POST",body:JSON.stringify(pin)}
  ));
}

export type PrepareImportDelegation=components["schemas"]["PrepareImportDelegation"];
export type ImportDelegationRecord=components["schemas"]["ImportDelegationRecord"];
export type ImportDelegationList=components["schemas"]["ImportDelegationList"];
export type ImportDelegationRevoked=components["schemas"]["ImportDelegationRevoked"];
function delegationPath(org:string,project:string,job:string){
 return `${projectBase(org,project)}/jobs/${encodeURIComponent(job)}/delegations`;
}
/** Staged consent only. Never interpret a record as an active worker grant. */
export function prepareImportDelegation(client:ApiClient,org:string,project:string,job:string,input:PrepareImportDelegation){
 return wrapTransfer(()=>client.request<ImportDelegationRecord>(delegationPath(org,project,job),{method:"POST",body:JSON.stringify(input)}));
}
export function listImportDelegations(client:ApiClient,org:string,project:string,job:string){
 return wrapTransfer(()=>client.request<ImportDelegationList>(delegationPath(org,project,job)));
}
export function revokeImportDelegation(client:ApiClient,org:string,project:string,job:string,grant:string){
 return wrapTransfer(()=>client.request<ImportDelegationRevoked>(`${delegationPath(org,project,job)}/${encodeURIComponent(grant)}/revoke`,{method:"POST"}));
}

export async function getDerivedArtifact(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  artifactId: string
): Promise<DerivedArtifact> {
  return wrapTransfer(() =>
    client.request<DerivedArtifact>(
      `${projectBase(organizationId, projectId)}/artifacts/${encodeURIComponent(artifactId)}`
    )
  );
}

export function artifactDownloadUrl(
  organizationId: string,
  projectId: string,
  artifactId: string
): string {
  return `/api/v1${projectBase(organizationId, projectId)}/artifacts/${encodeURIComponent(artifactId)}/download`;
}

export async function downloadDerivedArtifact(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  artifactId: string
): Promise<{ bytes: ArrayBuffer; sha256: string | null; contentType: string | null }> {
  return wrapTransfer(async () => {
    const response = await client.requestRaw(
      `${projectBase(organizationId, projectId)}/artifacts/${encodeURIComponent(artifactId)}/download`
    );
    return {
      bytes: await response.arrayBuffer(),
      sha256: response.headers.get("x-content-sha256"),
      contentType: response.headers.get("content-type")
    };
  });
}

export type CloudStorageQuota = components["schemas"]["CloudStorageQuota"];
export type CloudUploadState = components["schemas"]["CloudUploadState"];
export type CloudUpload = components["schemas"]["CloudUpload"];

/** ADR-010 candidate: 404 unless the server enables cloud upload candidates. */
export async function getCloudStorageQuota(
  client: ApiClient,
  organizationId: string,
  projectId: string
): Promise<CloudStorageQuota> {
  return wrapTransfer(() =>
    client.request<CloudStorageQuota>(`${projectBase(organizationId, projectId)}/cloud-storage/quota`)
  );
}

/** ADR-010 candidate: the caller's own upload session; 404 for anyone else's. */
export async function getCloudUpload(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  uploadId: string
): Promise<CloudUpload> {
  return wrapTransfer(() =>
    client.request<CloudUpload>(
      `${projectBase(organizationId, projectId)}/cloud-uploads/${encodeURIComponent(uploadId)}`
    )
  );
}

export type CloudUploadList = components["schemas"]["CloudUploadList"];
export type ResumeCloudUpload = components["schemas"]["ResumeCloudUpload"];

/** ADR-010 candidate: one page of the caller's own sessions, newest first. Not a bucket listing. */
export async function listCloudUploads(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  page: { limit?: number; cursor?: string } = {}
): Promise<CloudUploadList> {
  const query = new URLSearchParams();
  if (page.limit !== undefined) query.set("limit", String(page.limit));
  if (page.cursor !== undefined) query.set("cursor", page.cursor);
  const suffix = query.toString() ? `?${query.toString()}` : "";
  return wrapTransfer(() =>
    client.request<CloudUploadList>(`${projectBase(organizationId, projectId)}/cloud-uploads${suffix}`)
  );
}

export type StartCloudUpload = components["schemas"]["StartCloudUpload"];
export type CloudPartUpload = components["schemas"]["CloudPartUpload"];

function cloudUploadPath(organizationId: string, projectId: string, uploadId: string): string {
  return `${projectBase(organizationId, projectId)}/cloud-uploads/${encodeURIComponent(uploadId)}`;
}

/** QA-only ADR-010 candidate: reserve quota (idempotent per key) and create the provider upload. */
export async function startCloudUpload(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: StartCloudUpload
): Promise<CloudUpload> {
  return wrapTransfer(() =>
    client.request<CloudUpload>(`${projectBase(organizationId, projectId)}/cloud-uploads`, {
      method: "POST",
      body: JSON.stringify(input)
    })
  );
}

/** QA-only candidate: a short-lived signed part URL. Never log or persist the result. */
export async function presignCloudUploadPart(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  uploadId: string,
  partNumber: number
): Promise<CloudPartUpload> {
  return wrapTransfer(() =>
    client.request<CloudPartUpload>(
      `${cloudUploadPath(organizationId, projectId, uploadId)}/parts/${partNumber}/presign`,
      { method: "POST" }
    )
  );
}

/** QA-only candidate: confirm a re-selected file hashes to the stored plan. Changes nothing. */
export async function verifyCloudUploadResume(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  uploadId: string,
  input: ResumeCloudUpload
): Promise<CloudUpload> {
  return wrapTransfer(() =>
    client.request<CloudUpload>(`${cloudUploadPath(organizationId, projectId, uploadId)}/resume`, {
      method: "POST",
      body: JSON.stringify(input)
    })
  );
}

export type PublishCloudRaster = components["schemas"]["PublishCloudRaster"];
export type PublishedCloudRaster = components["schemas"]["PublishedCloudRaster"];

/**
 * QA-only candidate: publish the caller's own committed GeoTIFF upload as a project raster
 * layer. Idempotent per upload (`created` is false when it already existed).
 */
export async function publishCloudUploadRaster(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  input: PublishCloudRaster
): Promise<{ layer: PublishedCloudRaster; created: boolean }> {
  return wrapTransfer(async () => {
    const response = await client.requestRaw(`${projectBase(organizationId, projectId)}/raster/layers/from-cloud-upload`, {
      method: "POST",
      body: JSON.stringify(input)
    });
    return { layer: (await response.json()) as PublishedCloudRaster, created: response.status === 201 };
  });
}

/** QA-only candidate: verify, complete once and commit. Committed is not published. */
export async function completeCloudUpload(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  uploadId: string,
  revision: number
): Promise<CloudUpload> {
  return wrapTransfer(() =>
    client.request<CloudUpload>(`${cloudUploadPath(organizationId, projectId, uploadId)}/complete`, {
      method: "POST",
      body: JSON.stringify({ revision })
    })
  );
}

/** QA-only candidate: refused while a provider outcome is unknown. */
export async function abortCloudUpload(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  uploadId: string,
  revision: number
): Promise<CloudUpload> {
  return wrapTransfer(() =>
    client.request<CloudUpload>(`${cloudUploadPath(organizationId, projectId, uploadId)}/abort`, {
      method: "POST",
      body: JSON.stringify({ revision })
    })
  );
}
