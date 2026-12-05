import {describe,it,expect} from "vitest";
import {entryRoute,desktopEntry,detachedEntry} from "./entry-route";
describe("route-specific entry", () => {
  it.each([
    ["/mobile/authorize","mobileConsent"],["/mobile/callback","mobileCallback"],
    ["/desktop/authorize","desktopConsent"],["/desktop/callback","desktopCallback"],
    ["/devui/desktop/authorize","desktopConsent"],["/devui/desktop/callback","desktopCallback"],
  ] as const)("keeps fixed native authorization route %s before query routes", (path,route)=>{
    expect(entryRoute(path,"?qgis_connect=1&auth_complete=1&marketplace=1")).toBe(route);
  });
  it.each(["/desktop","/desktop/callback/extra","/desktop/authorize-other"])("does not select consent for lookalike path %s",path=>expect(entryRoute(path,"")).toBe("workspace"));
  it.each(["/offline-field/o/p","/devui/offline-field/o/p/"])("prioritizes offline route %s",path=>expect(entryRoute(path,"?qgis_connect=1")).toBe("offline"));
  it.each([["?qgis_connect=1&auth_complete=1","qgis"],["?auth_complete=1&marketplace=1","auth"],["?marketplace=1&developer=1","marketplace"],["?developer=1","developer"],["?marketplace=0","workspace"],["","workspace"]])("maps %s to %s",(query,route)=>expect(entryRoute("/app",query)).toBe(route));
  it.each(["/features","/download","/download/archive","/docs","/plugins","/community","/changelog"])("routes public page %s",path=>expect(entryRoute(path,"")).toBe("public"));
  it("keeps auth precedence on public routes",()=>expect(entryRoute("/download","?auth_complete=1")).toBe("auth"));
  it("preserves deep workspace paths",()=>expect(entryRoute("/app/organizations/o/projects/p/cad","")).toBe("workspace"));
  it("does not treat incomplete paths as offline",()=>expect(entryRoute("/offline-field/o","")).toBe("workspace"));
});

describe("native studio entry",()=>{
  it("selects Studio at all packaged Tauri origins without requiring a build flag",()=>{
    for(const url of ["http://tauri.localhost/","https://tauri.localhost/","tauri://localhost/index.html"])expect(desktopEntry(new URL(url))).toBe(true);
  });
  it("never chooses the native entry for normal web or lookalike origins",()=>{
    for(const url of ["https://openvietgis.cloud/","http://localhost:5173/","https://tauri.localhost.evil/","http://tauri.localhost:8080/","http://user@tauri.localhost/"])expect(desktopEntry(new URL(url))).toBe(false);
  });
  it("retains explicit desktop build mode",()=>{expect(desktopEntry(new URL("http://localhost:5173/"),true)).toBe(true)});
});

it("selects the detached entry only on marked packaged origins",()=>{
  expect(detachedEntry(new URL("tauri://localhost/"),true)).toBe(true);
  expect(detachedEntry(new URL("https://tauri.localhost/"),false)).toBe(false);
  expect(detachedEntry(new URL("https://openvietgis.cloud/"),true)).toBe(false);
  expect(detachedEntry(new URL("https://tauri.localhost.evil/"),true)).toBe(false);
});
