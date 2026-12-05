import {describe,it,expect} from "vitest";
import {readWorkspaceRoute,workspaceEntryPath,selectWorkspaceId,isWorkspaceMapRoute} from "./route-compat";
describe("workspace compatibility",()=>{
 it.each(["/app","", "/devui/app"])("maps project workbench from %s",base=>expect(readWorkspaceRoute(base+"/organizations/org2/projects/project2/queries")).toMatchObject({org:"org2",project:"project2",tool:"queries"}));
 it("ignores unknown and prototype names",()=>{expect(readWorkspaceRoute("/app/organizations/o/projects/p/toString").tool).toBeNull();expect(readWorkspaceRoute("/app/organizations/o/projects/p/map").tool).toBeNull()});
 it("distinguishes the canonical map from the catalog without changing the route object contract",()=>{const base="/app/organizations/o/projects/p/";expect(readWorkspaceRoute(base+"spatial")).toEqual({org:"o",project:"p",tool:null,account:false});expect(isWorkspaceMapRoute(base+"spatial")).toBe(true);expect(isWorkspaceMapRoute(base+"map")).toBe(true);expect(isWorkspaceMapRoute("/devui"+base+"map")).toBe(true);expect(readWorkspaceRoute(base+"catalog")).toEqual({org:"o",project:"p",tool:"spatial",account:false});expect(isWorkspaceMapRoute(base+"catalog")).toBe(false);expect(isWorkspaceMapRoute("/app/organizations/%E0/projects/p/map")).toBe(false)});
 it("rejects malformed encoding",()=>expect(readWorkspaceRoute("/app/organizations/%E0/projects/p/queries").org).toBe(""));
});

describe("workspace entry path",()=>{
 it.each(["/app","/app/organizations/o/projects/p/spatial","/organizations/o/projects","/organizations/o/projects/p/queries"])("preserves workspace navigation %s",path=>expect(workspaceEntryPath(path)).toBe(path));
 it.each(["/","/login","/unrelated"])("normalizes public entry %s",path=>expect(workspaceEntryPath(path)).toBe("/app"));
 it("keeps dedicated preview entries",()=>{expect(workspaceEntryPath("/devui/")).toBe("/devui/");expect(workspaceEntryPath("/rewrite/copilot.html")).toBe("/rewrite/copilot.html")});
});

describe("workspace scope selection",()=>{
 it("does not substitute another project for an inaccessible explicit ID",()=>expect(selectWorkspaceId("missing",["other"],["other"])).toBe(""));
 it("honors an explicit authorized scope over resume preferences",()=>expect(selectWorkspaceId("requested",["other","requested"],["other"])).toBe("requested"));
 it("resumes only an available scope on unscoped entry",()=>expect(selectWorkspaceId("",["other","valid"],["missing","valid"])).toBe("valid"));
 it("uses an available fallback only when no scope was requested",()=>{expect(selectWorkspaceId("",["other"],["missing"])).toBe("other");expect(selectWorkspaceId("",[],["missing"])).toBe("")});
});
