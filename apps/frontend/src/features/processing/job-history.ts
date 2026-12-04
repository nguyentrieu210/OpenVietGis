import type {ProcessingJob} from "../../../../../packages/client-sdk/src/platform";
import type {ProcessingRequest} from "../../../../web-next/src/workbenches/features/platform/processing-request";

// The E08 wire includes both IDs; older SDK types omit them.
export function belongsToProject(job: ProcessingJob, org: string, project: string) {
  return "organization_id" in job && job.organization_id === org &&
    "project_id" in job && job.project_id === project;
}

export function retryableAttempt(job: ProcessingJob) {
  return job.status === "failed" && job.error_code !== "RECOVERY_QUARANTINED";
}

function sameFields(a: Record<string, unknown>, b: Record<string, unknown>) {
  return Object.keys(a).length === Object.keys(b).length &&
    Object.entries(a).every(([key, value]) => Object.hasOwn(b, key) && b[key] === value);
}

export function matchesSubmission(job: ProcessingJob, request: ProcessingRequest) {
  return (job.status !== "succeeded" || !!job.output_layer_id && !!job.output_source_id) &&
    job.input_refs?.input_layer_id === request.input_layer_id &&
    (job.input_refs?.overlay_layer_id ?? null) === request.overlay_layer_id &&
    !!job.parameters && sameFields(job.parameters, request.parameters);
}

export function sameJob(reviewed: ProcessingJob, current: ProcessingJob) {
  if (!reviewed.id || !reviewed.operation_id || current.id !== reviewed.id ||
      current.operation_id !== reviewed.operation_id || current.algorithm_id !== reviewed.algorithm_id ||
      current.output_name !== reviewed.output_name) return false;
  const pins = reviewed.input_refs ?? {};
  const fresh = current.input_refs ?? {};
  return sameFields(pins, fresh) && sameFields(reviewed.parameters ?? {}, current.parameters ?? {});
}

export function sameAttempt(reviewed: ProcessingJob, current: ProcessingJob) {
  return sameJob(reviewed, current) && reviewed.status === current.status &&
    reviewed.attempt_count === current.attempt_count && reviewed.error_code === current.error_code;
}
