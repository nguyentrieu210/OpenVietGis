import {loadCsrfToken} from "./auth";
import {ApiClient, projectApiPath} from "./http";

export const navigationBookmarkLimit = 100;

export interface NavigationBookmark {
  id: string;
  label: string;
  point: [number, number];
  extent?: [number, number, number, number];
  source: string;
  attribution?: string;
  osm_id?: number;
  osm_type?: string;
}

export interface NavigationBookmarkSnapshot {
  scope: {account_id: string; organization_id: string; project_id: string};
  crs: "EPSG:4326";
  revision: number;
  items: NavigationBookmark[];
}

function bookmarksPath(organization: string, project: string): string {
  return projectApiPath(organization, project) + "/me/navigation-bookmarks";
}

export function getNavigationBookmarks(
  client: ApiClient, organization: string, project: string, signal: AbortSignal,
): Promise<NavigationBookmarkSnapshot> {
  return client.request(bookmarksPath(organization, project), {signal, cache: "no-store"});
}

export async function saveNavigationBookmarks(
  client: ApiClient, organization: string, project: string, snapshot: NavigationBookmarkSnapshot, signal: AbortSignal,
): Promise<NavigationBookmarkSnapshot> {
  await loadCsrfToken(client);
  signal.throwIfAborted();
  return client.request(bookmarksPath(organization, project), {
    method: "PUT", body: JSON.stringify(snapshot), signal, cache: "no-store",
  });
}
