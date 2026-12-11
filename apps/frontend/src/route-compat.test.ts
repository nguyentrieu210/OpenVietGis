import {describe,it,expect} from "vitest";
import {readWorkspaceRoute,workspaceEntryPath,selectWorkspaceId,isWorkspaceMapRoute,erpSurveyLink} from "./route-compat";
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

describe("ERP survey link", () => {
 const org = "e8c9c3e6-adb3-4f58-9ebd-c7ef79b7a41e";
 const project = "96384bc4-a297-40a9-8a19-afb915b6b3ef";
 const verified = {organization_id: org, project_id: project};

 it.each(["https://erp.example.test", "https://erp.example.test/"])(
  "links the verified project to the ERP landing page at %s",
  (origin) => {
   const href = erpSurveyLink(origin, org, project, verified);
   expect(href).toBe(`https://erp.example.test/?ovg_org=${org}&ovg_project=${project}`);
  }
 );

 it.each([
  undefined, "", "/app", "http://erp.example.test", "https://erp.example.test/app",
  "https://erp.example.test/?return=elsewhere", "https://erp.example.test/#details",
  "https://user@erp.example.test", "https://erp.example.test/..",
  " https://erp.example.test", "https://erp.example.test?"
 ])("rejects unapproved origin syntax %s", (origin) => {
  expect(erpSurveyLink(origin, org, project, verified)).toBeNull();
 });

 it("requires the authorized catalog response to match both current project identifiers", () => {
  const origin = "https://erp.example.test";
  expect(erpSurveyLink(origin, org, project, null)).toBeNull();
  expect(erpSurveyLink(origin, org, project, {...verified, organization_id: project})).toBeNull();
  expect(erpSurveyLink(origin, org, project, {...verified, project_id: org})).toBeNull();
  expect(erpSurveyLink(origin, org, "", {...verified, project_id: ""})).toBeNull();
  expect(erpSurveyLink(origin, "other-org", project, {...verified, organization_id: "other-org"})).toBeNull();
 });
});
