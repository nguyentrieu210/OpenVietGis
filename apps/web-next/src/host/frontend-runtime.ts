import {desktopEntry,detachedEntry,entryRoute,type EntryRoute} from "../entry-route";

// One frontend bundle; the host only decides which adapters may run.
// A query parameter or arbitrary page variable must never grant native access.
export type FrontendHost = "web"|"desktop";
export type FrontendView = "web"|"desktop"|"detached";
export type FrontendRuntime = Readonly<{
 host:FrontendHost;
 view:FrontendView;
 route:EntryRoute;
 capabilities:Readonly<{
   nativeFiles:boolean;
   nativeProcessing:boolean;
   nativeWindows:boolean;
   browserServiceWorker:boolean;
 }>;
}>;
export function resolveFrontendRuntime(
 url:URL,
 options:Readonly<{desktopBuild?:boolean;detachedMarker?:boolean}>={},
):FrontendRuntime {
 const route=entryRoute(url.pathname,url.search);
 const desktop=desktopEntry(url,options.desktopBuild===true);
 const detached=desktop&&detachedEntry(url,options.detachedMarker===true);
 const view:FrontendView=detached?"detached":desktop?"desktop":"web";
 return {
   host:desktop?"desktop":"web",
   view,
   route,
   capabilities:{
     nativeFiles:desktop,
     nativeProcessing:desktop&&!detached,
     nativeWindows:desktop&&!detached,
     browserServiceWorker:!desktop,
   },
 };
}
