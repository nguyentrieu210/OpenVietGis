import {describe,it,expect} from "vitest";
import {resolveFrontendRuntime} from "./frontend-runtime";

describe("one frontend / two hosts routing",()=>{
 it("uses the browser host for ordinary web workspaces and ignores untrusted query flags",()=>{
   const x=resolveFrontendRuntime(new URL("https://openvietgis.cloud/app?desktop=1"));
   expect(x.host).toBe("web");
   expect(x.view).toBe("web");
   expect(x.capabilities.nativeFiles).toBe(false);
   expect(x.capabilities.browserServiceWorker).toBe(true);
 });
 it("keeps the same web route without promoting arbitrary localhost or hashes",()=>{
   const x=resolveFrontendRuntime(new URL("http://localhost:5173/app#desktop"));
   expect(x.view).toBe("web");
 });
 it("loads the Tauri host while retaining the same frontend route resolver",()=>{
   const x=resolveFrontendRuntime(new URL("http://tauri.localhost/app"));
   expect(x.host).toBe("desktop");
   expect(x.route).toBe("workspace");
   expect(x.capabilities.nativeProcessing).toBe(true);
   expect(x.capabilities.browserServiceWorker).toBe(false);
 });
 it("limits detached native windows to the packaged host",()=>{
   const real=resolveFrontendRuntime(new URL("tauri://localhost/app"),{detachedMarker:true});
   const fake=resolveFrontendRuntime(new URL("https://openvietgis.cloud/app"),{detachedMarker:true});
   expect(real.view).toBe("detached");
   expect(real.capabilities.nativeProcessing).toBe(false);
   expect(fake.view).toBe("web");
 });
 it("supports a desktop QA build on an isolated development origin",()=>{
   expect(resolveFrontendRuntime(new URL("http://127.0.0.1:5173/app"),{desktopBuild:true}).view).toBe("desktop");
 });
});
