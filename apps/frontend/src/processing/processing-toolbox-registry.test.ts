import { describe, expect, it } from "vitest";
import type { ProcessingAlgorithm } from "@openvietgis/client-sdk";
import type { CoreCommand } from "../CoreCommandBar";
import {
  filterProcessingToolboxEntries,
  processingToolboxEntries,
  groupProcessingToolboxEntries,
  searchProcessingToolboxEntries
} from "./processing-toolbox-registry";

const command = (alias: string, disabled = false): CoreCommand => ({
  alias,
  label: alias,
  group: "Phân tích",
  disabled,
  run: () => undefined
});

const algorithm = (
  id: ProcessingAlgorithm["id"],
  overrides: Partial<ProcessingAlgorithm> = {}
): ProcessingAlgorithm => ({
  id,
  name: id,
  description: id + " vector analysis",
  provider_id: "openvietgis",
  provider_name: "OpenVietGIS Core",
  category: "vector",
  capabilities: ["vector.read", "geometry." + id],
  required_inputs: ["input_layer_id"],
  parameters_schema: {},
  ...overrides
});

describe("processing toolbox registry", () => {
  it("shows only commands advertised by the server registry", () => {
    const commands = [
      command("BUFFER"),
      command("CLIP"),
      command("DISSOLVE"),
      command("NDVI"),
      command("SLOPE"),
      command("TOOLBOX")
    ];
    const entries = processingToolboxEntries(commands, [
      algorithm("buffer"),
      algorithm("clip"),
      algorithm("dissolve")
    ]);

    expect(entries.map(entry => entry.command.alias)).toEqual(["BUFFER", "CLIP", "DISSOLVE"]);
  });

  it("fails closed when provider or capability metadata is missing", () => {
    const incomplete = { ...algorithm("buffer"), provider_id: "", capabilities: [] };
    expect(processingToolboxEntries([command("BUFFER")], [incomplete])).toEqual([]);
  });

  it("filters by provider, category, capability, and current availability", () => {
    const entries = processingToolboxEntries(
      [command("BUFFER"), command("CLIP", true), command("DISSOLVE")],
      [
        algorithm("buffer"),
        algorithm("clip", { provider_id: "postgis", provider_name: "PostGIS", category: "overlay" }),
        algorithm("dissolve")
      ]
    );

    expect(filterProcessingToolboxEntries(entries, { providerId: "postgis" }).map(x => x.command.alias))
      .toEqual(["CLIP"]);
    expect(filterProcessingToolboxEntries(entries, { category: "vector" }).map(x => x.command.alias))
      .toEqual(["BUFFER", "DISSOLVE"]);
    expect(filterProcessingToolboxEntries(entries, { capability: "geometry.dissolve" }).map(x => x.command.alias))
      .toEqual(["DISSOLVE"]);
    expect(filterProcessingToolboxEntries(entries, { availableOnly: true }).map(x => x.command.alias))
      .toEqual(["BUFFER", "DISSOLVE"]);
  });

  it("searches provider capability metadata and algorithm help", () => {
    const entries = processingToolboxEntries(
      [command("BUFFER"), command("CLIP")],
      [
        algorithm("buffer"),
        algorithm("clip", { description: "Clip input to an overlay polygon" })
      ]
    );

    expect(searchProcessingToolboxEntries(entries, "overlay").map(x => x.command.alias)).toEqual(["CLIP"]);
    expect(searchProcessingToolboxEntries(entries, "geometry.buffer").map(x => x.command.alias)).toEqual(["BUFFER"]);
    expect(searchProcessingToolboxEntries(entries, "PostGIS").map(x => x.command.alias)).toEqual([]);
  });
});

it("routes all native processing commands only when advertised",()=>{
 const commands=["UNION","REPROJECT","SPATIALJOIN"].map(x=>command(x));
 expect(processingToolboxEntries(commands,[algorithm("union"),algorithm("reproject"),algorithm("spatial_join")]).map(e=>e.command.alias)).toEqual(["UNION","REPROJECT","SPATIALJOIN"]);
 expect(processingToolboxEntries(commands,[algorithm("union")]).map(e=>e.command.alias)).toEqual(["UNION"]);
});

it("maps every SPEC 089/095 registry id to its analysis command",()=>{
 const ids=["symmetric_difference","merge_layers","centroids","convex_hull","simplify","smooth","densify","line_intersections","count_points_in_polygon","nearest_neighbour","points_along_lines","locate_points_on_lines","dbscan","kmeans","voronoi","delaunay","distance_matrix","hotspot","kde_heatmap","idw","kriging","split_by_attribute","topology_check"] as const;
 const aliases=["SYMDIFF","MERGELAYERS","CENTROIDS","CONVEXHULL","SIMPLIFYLAYER","SMOOTH","DENSIFY","LINEINTERSECT","COUNTPOINTS","NEARESTJOIN","POINTSALONG","LOCATEALONG","DBSCAN","KMEANS","VORONOI","DELAUNAY","DISTMATRIX","HOTSPOT","HEATMAP","IDW","KRIGING","SPLITLAYER","TOPOCHECK"];
 expect(processingToolboxEntries(aliases.map(a=>command(a)),ids.map(id=>algorithm(id))).map(e=>e.command.alias)).toEqual(aliases);
});


it("groups the advertised algorithms once by workflow without inventing capabilities",()=>{
 const entries=processingToolboxEntries([command("BUFFER"),command("IDW"),command("REPROJECT"),command("TOPOCHECK")],[algorithm("buffer"),algorithm("idw"),algorithm("reproject"),algorithm("topology_check")]);
 const groups=groupProcessingToolboxEntries(entries);
 expect(groups.map(g=>g.id)).toEqual(["overlay","layers","surface","quality"]);
 expect(groups.flatMap(g=>g.entries).map(e=>e.algorithm.id).sort()).toEqual(entries.map(e=>e.algorithm.id).sort());
 expect(groupProcessingToolboxEntries([])).toEqual([]);
});
