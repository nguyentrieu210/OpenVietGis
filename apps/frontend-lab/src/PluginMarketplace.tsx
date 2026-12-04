import {useEffect,useState} from "react";
import {Alert,Button,Card,Empty,Input,Select,Space,Spin,Tag} from "@openvietgis/ui-react/arco";
import {IconSearch} from "@openvietgis/ui-react/arco-icons";
import {listMarketplace,listMarketplaceV2,type MarketplaceRelease,type MarketplaceV2Metadata} from "@openvietgis/client-sdk";
import {matchesPlugin} from "@openvietgis/ui-react/workbench/catalog-search";
import {installed} from "../../web-next/src/official-module-registry";
import {repository,type Lang} from "../../web-next/src/public-site/release";
import {sourceModules} from "./official-module-manifests";
import {apiClient} from "../../frontend/src/platform/web";

type Kind="official"|"source"|"v1"|"v2";
type Status="loading"|"ready"|"error";
type Catalog<T>={items:T[];status:Status};
type Entry={
  kind:Kind;id:string;name:string;version:string;publisher:string;description:string;
  platforms:string[];permissions:string[];capabilities:string[];aliases:string[];
  api:string;license?:boolean;action?:string;
};
const initial=<T,>():Catalog<T>=>({items:[],status:"loading"});
const capabilities:Record<string,[string,string]>={
  host_context:["Ngữ cảnh SDK","SDK context"],host_notice:["Thông báo","Notifications"],map_view:["Vùng bản đồ","Map view"],
  map_selection:["Hình học đang chọn","Selected geometry"],map_navigate:["Điều hướng","Map navigation"],
  map_overlay:["Lớp bản đồ","Map overlay"],tool_register:["Công cụ","Tools"],
};

export function PluginMarketplace({lang,onOpen}:{lang:Lang;onOpen?:()=>void}) {
  const t=(vi:string,en:string)=>lang==="vi"?vi:en;
  const [v1,setV1]=useState(initial<MarketplaceRelease>);
  const [v2,setV2]=useState<Catalog<MarketplaceV2Metadata>&{enabled:boolean}>({...initial(),enabled:false});
  const [revision,retry]=useState(0),[query,setQuery]=useState("");
  const [filter,setFilter]=useState<Kind|"all">("all"),[sort,setSort]=useState("name");
  useEffect(()=>{
    const controller=new AbortController();
    const {signal}=controller;
    setV1(initial());setV2({...initial(),enabled:false});
    listMarketplace(apiClient,signal).then(r=>{if(!signal.aborted)setV1({items:r.items,status:"ready"});})
      .catch(()=>{if(!signal.aborted)setV1({items:[],status:"error"});});
    listMarketplaceV2(apiClient,"web","1.0.0",signal).then(r=>{if(!signal.aborted)setV2({items:r.items,status:"ready",enabled:r.web_read_only_enabled===true});})
      .catch(()=>{if(!signal.aborted)setV2({items:[],status:"error",enabled:false});});
    return ()=>controller.abort();
  },[revision]);
  const labels:Record<Kind,string>={official:t("Plugin chính thức","Bundled plugin"),source:t("Manifest mã nguồn","Source manifest"),v1:"Partner SDK v1",v2:"Plugin v2"};
  const entries:Entry[]=[
    ...sourceModules.map((m):Entry=>{
      const module=installed.find(i=>i.extension_key===m.extension_key);
      return {kind:module?"official":"source",id:m.extension_key,name:(lang==="en"&&module?.listing?.nameEn)||m.display_name,version:m.version,
        publisher:"OpenVietGIS",description:(lang==="vi"&&module?.listing?.summary)||m.description||"",api:m.api_compatibility,
        capabilities:m.capabilities??[],permissions:m.permissions??[],platforms:module?["WebGIS"]:[],aliases:[m.display_name,m.description??"",...(module?.listing?.searchAliases??[])],
        action:module?t("Mở GIS Studio để kích hoạt","Open GIS Studio to activate"):undefined};
    }),
    ...v1.items.map(({manifest:m,publisher_name,publisher_id}):Entry=>({kind:"v1",id:m.extension_key,name:m.display_name,
      publisher:publisher_name,version:m.version,description:m.description,api:m.api_compatibility??"",capabilities:m.capabilities??[],
      permissions:m.permissions??[],platforms:[],aliases:[publisher_id],action:t("Cài đặt trong GIS Studio","Install in GIS Studio")})),
    ...v2.items.map(({envelope:e,release_digest,license_required}):Entry=>({kind:"v2",id:e.extension_key,name:e.extension_key,
      publisher:e.publisher_id,version:e.version,description:t("Thông tin bản phát hành đã xác minh.","Verified release metadata."),
      api:e.host_api_range,permissions:e.permissions,platforms:e.platforms,capabilities:[],aliases:[release_digest],license:license_required,
      action:v2.enabled&&e.platforms.includes("web")?t("Xem trong GIS Studio","View in GIS Studio"):undefined})),
  ];
  const shown=entries.filter(m=>(filter==="all"||m.kind===filter)&&matchesPlugin(query,[m.id,m.name,m.description,m.publisher,m.version,...m.aliases,...m.permissions,...m.platforms]))
    .sort((a,b)=>(sort==="name"?1:-1)*a.name.localeCompare(b.name,lang));
  const statuses=[...(filter==="all"||filter==="v1"?[v1.status]:[]),...(filter==="all"||filter==="v2"?[v2.status]:[])];
  const loading=statuses.includes("loading"),error=statuses.includes("error");
  return <section className="lab-public-page landing-container" aria-labelledby="marketplace-title">
    <div className="lab-page-heading"><h1 id="marketplace-title">Plugin Marketplace</h1>
      <p>{t("Khám phá plugin, xem quyền truy cập và phiên bản tương thích trước khi mở trong GIS Studio.","Discover plugins and review permissions and compatibility before opening GIS Studio.")}</p></div>
    <div className="lab-filter-row" id="plugin-catalog">
      <Input allowClear prefix={<IconSearch/>} value={query} onChange={setQuery} aria-label={t("Tìm plugin","Search plugins")} placeholder={t("Tên plugin, tác giả, mô tả…","Name, publisher, description…")}/>
      <Select aria-label={t("Loại plugin","Plugin type")} value={filter} onChange={setFilter} options={[{value:"all",label:t("Tất cả","All plugins")},...Object.entries(labels).map(([value,label])=>({value,label}))]}/>
      <Select aria-label={t("Sắp xếp","Sort")} value={sort} onChange={setSort} options={[{value:"name",label:"A–Z"},{value:"reverse",label:"Z–A"}]}/>
    </div>
    <div role="status">{loading?<Spin tip={t("Đang tải danh mục…","Loading catalog…")}/>:t(shown.length+" kết quả",shown.length+" results")}</div>
    {error&&<Alert type="warning" title={t("Danh mục máy chủ chưa đầy đủ","Server catalog incomplete")} content={<Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button>}/>}
    <div className="lab-card-grid">{shown.map(m=><Card key={JSON.stringify([m.kind,m.id,m.publisher,m.version])} className="lab-plugin-card">
      <Tag color={m.kind==="official"?"arcoblue":"gray"}>{labels[m.kind]}</Tag><h2>{m.name}</h2><p className="lab-muted">{m.publisher} · v{m.version}</p><p>{m.description}</p>
      {m.kind==="v1"&&<p>{t("✓ Đã ký và duyệt","✓ Signed and reviewed")}</p>}
      <Space wrap>{m.platforms.map(v=><Tag key={v}>{v}</Tag>)}</Space>
      <details><summary>{t("Quyền và tương thích","Permissions and compatibility")}</summary>
        {m.api&&<p>API {m.api}</p>}<p>{m.permissions.length?m.permissions.map(p=><code className="lab-permission" key={p}>{p}</code>):t("Không khai báo quyền","No declared permissions")}</p>
        {!!m.capabilities.length&&<p>{m.capabilities.map(c=>capabilities[c]?.[lang==="vi"?0:1]??c).join(", ")}</p>}
        {m.kind==="v2"&&<p>{m.license?t("Yêu cầu giấy phép","License required"):t("Không có yêu cầu giấy phép trong metadata","No license requirement in metadata")}</p>}
      </details>
      {m.action?(onOpen?<Button type="outline" onClick={onOpen}>{m.action}</Button>:<Button type="outline" href="/app">{m.action}</Button>)
        :<p className="lab-muted">{m.kind==="v2"?t("Chỉ xem metadata · runtime chưa bật","Metadata only · runtime disabled"):t("Chỉ có manifest mã nguồn","Source manifest only")}</p>}
    </Card>)}</div>
    {!shown.length&&!loading&&!error&&<div><Empty description={t("Không tìm thấy plugin","No matching plugins")}/><Button onClick={()=>{setQuery("");setFilter("all");}}>{t("Xóa bộ lọc","Clear filters")}</Button></div>}
    <Space wrap><Button href={repository+"/blob/main/docs/partner-plugin-sdk.md"}>{t("Tài liệu SDK","SDK documentation")}</Button><Button href="/?developer=1">Developer Portal</Button></Space>
  </section>;
}
