import {expect, it} from "vitest";
import {ApiClient} from "@openvietgis/client-sdk";
import {readWorkbenchLayers} from "./layer-catalog";

const row = (id: string) => ({id, organization_id: "org", project_id: "project"});
const page = (items: unknown[], next_after_id: string | null = null) =>
  ({organization_id: "org", project_id: "project", items, next_after_id});
function clientFor(serve: (url: URL) => unknown) {
  return new ApiClient({baseUrl: "https://gis.example/api/v1", fetchImpl: async input =>
    Response.json(serve(new URL(String(input))))});
}

it("follows the scoped SDK cursor and preserves source order and IDs", async () => {
  const client = clientFor(url => {
    expect(url.pathname).toBe("/api/v1/organizations/org/projects/project/layers");
    expect(url.searchParams.get("limit")).toBe("100");
    return url.searchParams.get("after_id") === "a" ? page([row("b")]) : page([row("a")], "a");
  });
  expect((await readWorkbenchLayers(client, "org", "project", () => true)).items.map(l => l.id)).toEqual(["a", "b"]);
});

it("discards a late response after the active project changes", async () => {
  let current = true;
  const client = clientFor(() => {current = false; return page([row("a")], "a")});
  await expect(readWorkbenchLayers(client, "org", "project", () => current)).rejects.toThrow();
});

it("rejects a foreign page or layer and repeated IDs or cursor", async () => {
  for (const next of [
    {...page([row("b")]), organization_id: "other"},
    {...page([row("b")]), organization_id: undefined},
    page([{...row("b"), project_id: "other"}]),
    page([row("a")]),
    page([row("b")], "a"),
    page([], "b"),
  ]) {
    const client = clientFor(url => url.searchParams.has("after_id") ? next : page([row("a")], "a"));
    await expect(readWorkbenchLayers(client, "org", "project", () => true)).rejects.toThrow();
  }
});

it("returns the continuation at the bounded catalog limit", async () => {
  let requests = 0;
  const client = clientFor(() => {
    const first = requests++ * 100;
    return page(Array.from({length: 100}, (_, i) => row(String(first + i))), String(first + 99));
  });
  const result = await readWorkbenchLayers(client, "org", "project", () => true);
  expect(requests).toBe(20);
  expect(result.items).toHaveLength(2000);
  expect(result.next_after_id).toBe("1999");
});
