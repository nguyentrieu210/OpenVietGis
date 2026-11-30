import {projectApiPath, type ApiClient} from "./http";

export type ProjectLocatorKind = "all" | "layer" | "feature";

type PinnedHit = {
  layer_id: string;
  layer_name: string;
  layer_revision: number;
  source_id: string;
  content_revision: string;
  schema_revision: string;
  label: string;
};

export type ProjectLocatorHit = PinnedHit & (
  {kind: "layer"} | {kind: "feature"; feature_id: string}
);

export type ProjectLocatorResult = {
  account_id: string;
  organization_id: string;
  project_id: string;
  items: ProjectLocatorHit[];
  truncated: boolean;
};

export function searchProjectLocator(
  client: ApiClient, organization: string, project: string, q: string,
  kind: ProjectLocatorKind, signal: AbortSignal,
): Promise<ProjectLocatorResult> {
  const query = new URLSearchParams({q, kind});
  return client.request(`${projectApiPath(organization, project)}/navigation/locator?${query}`, {
    signal, cache: "no-store",
  });
}
