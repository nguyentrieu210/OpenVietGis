import {afterEach,describe,expect,it,vi} from "vitest";
import {desktop} from "../../../frontend/src/platform/desktop";
describe("desktop transport",()=>{
  afterEach(()=>vi.unstubAllGlobals());
  it("uses the allowlisted command and typed argument names",async()=>{
    const invoke=vi.fn().mockResolvedValue("job-id");
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    expect(await desktop.transform("workspace",4326,3857,[1,2])).toBe("job-id");
    expect(invoke).toHaveBeenCalledWith("desktop_start_transform",{handle:"workspace",source:4326,target:3857,xy:[1,2]});
    await desktop.cancel("workspace","job-id");
    expect(invoke).toHaveBeenCalledWith("desktop_cancel",{handle:"workspace",id:"job-id"});
  });
  it("rejects unbounded and invalid coordinate batches before IPC",()=>{
    const invoke=vi.fn();
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    for(const xy of [[],[1],[NaN,0],Array(8194).fill(0)])expect(()=>desktop.transform("w",4326,3857,xy)).toThrow("INVALID_BATCH");
    expect(invoke).not.toHaveBeenCalled();
  });
  it("decodes a bounded binary viewport, not a full-layer payload",async()=>{
    const data={generation:"1",data:{type:"FeatureCollection",features:[]},truncated:false};
    const invoke=vi.fn().mockResolvedValue(new TextEncoder().encode(JSON.stringify(data)).buffer);
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    expect(await desktop.viewport("workspace",[0,0,1,1])).toEqual(data);
    expect(invoke).toHaveBeenCalledWith("desktop_viewport",{handle:"workspace",bbox:[0,0,1,1]});
    invoke.mockResolvedValue(new ArrayBuffer(2*1024*1024+1));
    await expect(desktop.viewport("workspace",[0,0,1,1])).rejects.toThrow("RESOURCE_LIMIT");
  });
  it("rejects noncanonical or oversized resource IDs before IPC",async()=>{
    const invoke=vi.fn();
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    await expect(desktop.resource("https://example.org/tile")).rejects.toThrow("INVALID_RESOURCE");
    await expect(desktop.resource("ovg://v1/"+"x".repeat(512))).rejects.toThrow("INVALID_RESOURCE");
    expect(invoke).not.toHaveBeenCalled();
  });
  it("bounds resource replies and cancels an in-flight read",async()=>{
    let finish!: (value:ArrayBuffer)=>void;
    const invoke=vi.fn();
    invoke.mockImplementation((command:string)=>command==="desktop_resource"
      ? new Promise<ArrayBuffer>(resolve=>{finish=resolve})
      : Promise.resolve());
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    const controller=new AbortController();
    const pending=desktop.resource("ovg://v1/workspaces/00000000-0000-4000-8000-000000000001/layers/00000000-0000-4000-8000-000000000002/revisions/1/tilejson",controller.signal);
    await vi.waitFor(()=>expect(invoke).toHaveBeenCalledWith("desktop_resource",expect.any(Object)));
    const request=invoke.mock.calls.find(([command])=>command==="desktop_resource")![1] as {requestId:string};
    controller.abort();
    await vi.waitFor(()=>expect(invoke).toHaveBeenCalledWith("desktop_cancel_resource",{requestId:request.requestId}));
    finish(new ArrayBuffer(0));
    await expect(pending).rejects.toMatchObject({name:"AbortError"});

    invoke.mockReset().mockResolvedValue(new ArrayBuffer(4*1024*1024+1));
    await expect(desktop.resource("ovg://v1/workspaces/00000000-0000-4000-8000-000000000001/layers/00000000-0000-4000-8000-000000000002/revisions/1/tilejson")).rejects.toThrow("RESOURCE_LIMIT");
  });
  it("keeps GCP drafts scoped to a native project and sparse model",async()=>{
    const draft={version:1 as const,model_sha256:"a".repeat(64),epsg:"32648",datum:"",threshold:"0.1",marks:[]};
    const invoke=vi.fn().mockResolvedValueOnce(draft).mockResolvedValueOnce(undefined);
    vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
    expect(await desktop.photoGcpDraft("workspace","sparse")).toEqual(draft);
    await desktop.photoSaveGcpDraft("workspace","sparse",draft);
    expect(invoke.mock.calls).toEqual([
      ["desktop_photo_gcp_draft",{handle:"workspace",sparseId:"sparse"}],
      ["desktop_photo_save_gcp_draft",{handle:"workspace",sparseId:"sparse",draft}]
    ]);
  });
  it("uses scoped detached-window IPC without granting event subscriptions",async()=>{
    const payload={title:"Overview",project:"Project",mode:"GIS",status:"Ready"};
    const invoke=vi.fn().mockResolvedValueOnce("detached-0123456789abcdef0123456789abcdef").mockResolvedValueOnce(payload).mockResolvedValueOnce(true).mockResolvedValueOnce(undefined);
    const listen=vi.fn();vi.stubGlobal("window",{__TAURI__:{core:{invoke},event:{listen}}});
    const label=await desktop.openDetached(payload);expect(await desktop.detachedSnapshot()).toEqual(payload);
    expect(await desktop.updateDetached(label,payload)).toBe(true);await desktop.closeDetached();
    expect(invoke.mock.calls).toEqual([["desktop_open_detached",{payload}],["desktop_detached_snapshot"],["desktop_update_detached",{label,payload}],["desktop_close_detached"]]);
    expect(listen).not.toHaveBeenCalled();
  });
  it("fails closed without the desktop host",()=>{
    vi.stubGlobal("window",{});
    expect(()=>desktop.capabilities()).toThrow("DESKTOP_HOST_REQUIRED");
  });
});
