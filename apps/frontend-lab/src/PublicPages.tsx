import {lazy,useState} from "react";
import {Button,Card,Empty,Input,Select,Space,Tag} from "@openvietgis/ui-react/arco";
import {IconArrowRight,IconBook,IconDownload,IconGithub,IconHeart,IconLaunch,IconSearch} from "@openvietgis/ui-react/arco-icons";
import {content,platforms,repository,selectReleases,validRelease,type Lang,type Release} from "../../web-next/src/public-site/release";
import {normalizeCommand} from "@openvietgis/ui-react/commands/discovery";
import {featurePresentation} from "./LandingHeader";
import {guides} from "../../web-next/src/public-site/guides";
import "./pages.css";

const doc=(path:string)=>repository+"/blob/main/"+path;
const match=(q:string,fields:string[])=>normalizeCommand(q).split(/\s+/).filter(Boolean).every(x=>normalizeCommand(fields.join(" ")).includes(x));
function Heading({kicker,title,description}:{kicker:string;title:string;description:string}){
 return <div className="lab-page-heading"><span className="landing-kicker">{kicker}</span><h1>{title}</h1><p>{description}</p></div>;
}
function Features({lang}:{lang:Lang}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const [query,setQuery]=useState("");
 const rows=content.capabilities.filter(x=>match(query,[x.id,x.title.vi,x.title.en,x.summary.vi,x.summary.en,...x.platforms]));
 return <section className="lab-public-page landing-container">
  <Heading kicker="OPENVIETGIS / PRODUCTS" title={t("Năng lực nền tảng","Platform capabilities")} description={t("Tìm hiểu GIS, CAD, 3D, Ảnh Flycam, khảo sát, AI và hệ sinh thái plugin. Phạm vi theo bản build và nghiệm thu.","Explore GIS, CAD, 3D, UAV imagery, fieldwork, AI and plugins. Availability depends on the build and qualification.")}/>
  <div className="lab-filter-row"><Input allowClear prefix={<IconSearch/>} value={query} onChange={setQuery} placeholder={t("Tìm tính năng…","Find capabilities…")} aria-label={t("Tìm tính năng","Search capabilities")}/><span>{rows.length} / {content.capabilities.length}</span></div>
  <div className="lab-card-grid">{rows.map(item=>{const {icon:Icon,accent}=featurePresentation(item.id);return <Card key={item.id} id={"feature-"+item.id} className="landing-feature-card ovg-accent" data-accent={accent}>
   <div className="feature-icon"><Icon/></div><h2>{item.title[lang]}</h2><p>{item.summary[lang]}</p><Space wrap>{item.platforms.map(p=><Tag key={p}>{p}</Tag>)}</Space><p className="lab-muted">{item.limitations[lang]}</p><a className="landing-inline-link" href={repository+"/tree/main/"+item.evidence}>{t("Xem đặc tả và bằng chứng","View specification and evidence")} <IconLaunch/></a>
  </Card>;})}</div>{!rows.length&&<Empty description={t("Không tìm thấy tính năng","No matching capabilities")}/>}
 </section>;
}
function ReleaseCard({r,lang}:{r:Release;lang:Lang}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 return <Card className="lab-release-card" title={r.platform+" · "+r.arch} extra={<Tag color={r.channel==="stable"?"green":"orange"}>{r.channel}</Tag>}>
  <h3>{r.release_version} · {r.format}</h3>
  <p>{r.channel==="stable"?t("Đã nghiệm thu và ký","Accepted and signed"):t("Bản thử nghiệm đóng gói; chưa ký và chưa được nghiệm thu stable.","Packaged preview; unsigned and not qualified as stable.")}</p>
  <dl><dt>Source SHA</dt><dd><code>{r.source_sha}</code></dd><dt>{t("Chữ ký","Signature")}</dt><dd>{r.signature_status}</dd><dt>{t("Checksum bộ cài","Installer checksum")}</dt><dd><code>{r.sha256??t("Chưa xác minh","Not verified")}</code></dd>{r.channel==="preview"&&<><dt>Archive SHA-256</dt><dd><code>{r.archive_sha256}</code></dd><dt>{t("Hết hạn artifact","Artifact expiry")}</dt><dd>{r.expires_at.slice(0,10)}</dd></>}</dl>
  <Space wrap><Button type="primary" icon={<IconDownload/>} href={r.download_url}>{r.channel==="stable"?t("Tải stable","Download stable"):t("Tải preview ZIP","Download preview ZIP")}</Button><Button href={r.release_notes_url}>{t("Bằng chứng build","Build evidence")}</Button><Button type="text" href={r.requirements_url}>{t("Hướng dẫn","Instructions")}</Button></Space>
 </Card>;
}
function Downloads({lang,archive}:{lang:Lang;archive:boolean}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const [os,setOs]=useState<string>("windows"),[arch,setArch]=useState<string>("x64"),[channel,setChannel]=useState("stable");
 const arches=platforms.find(x=>x.id===os)?.arch??[];
 const releases=archive?content.releases.filter(x=>validRelease(x)):selectReleases(os,arch,channel);
 return <section className="lab-public-page landing-container">
 <Heading kicker="RELEASE CENTER" title={archive?t("Lịch sử phát hành","Release archive"):t("Tải OpenVietGIS","Download OpenVietGIS")} description={t("Chỉ hiển thị gói tải xuống đủ điều kiện từ manifest phát hành chính thức. Preview không phải stable.","Downloads are validated against the official release manifest. Preview is not stable.")}/>
 <Card className="lab-wide-card"><div className="lab-banner-row"><div><h2>WebGIS</h2><p>{t("Truy cập bằng trình duyệt, không cần cài đặt.","Open in your browser, no installation needed.")}</p></div><Button type="primary" href="/app">{t("Mở ứng dụng","Open application")} <IconArrowRight/></Button></div></Card>
 {!archive&&<div className="lab-filter-row lab-select-row">
 <label>{t("Hệ điều hành","Operating system")}<Select value={os} onChange={v=>{const p=platforms.find(x=>x.id===v);if(p){setOs(p.id);setArch(p.arch[0]);}}} options={platforms.map(p=>({label:p.label,value:p.id}))}/></label>
 <label>{t("Kiến trúc CPU","CPU architecture")}<Select value={arch} onChange={setArch} options={arches.map(a=>({label:a,value:a}))}/></label>
 <label>{t("Kênh phát hành","Release channel")}<Select value={channel} onChange={setChannel} options={[{label:"Stable",value:"stable"},{label:"Preview",value:"preview"}]}/></label>
 </div>}
 <div className="lab-release-list">{releases.map(r=><ReleaseCard key={r.platform+r.arch+r.channel+r.release_version} r={r} lang={lang}/>)}</div>
 {!releases.length&&<Card><Empty description={t("Chưa có bộ cài đã xác minh phù hợp","No matching verified installer")}/>{!archive&&channel==="stable"&&<div className="lab-centered"><Button onClick={()=>setChannel("preview")}>{t("Xem bản Preview","View Preview")}</Button></div>}</Card>}
 <Space wrap><Button href={archive?"/download":"/download/archive"}>{archive?t("Trung tâm tải xuống","Download center"):t("Lịch sử phiên bản","Release archive")}</Button><Button href="/changelog">Changelog</Button><Button href={repository+"/releases"}>GitHub Releases <IconLaunch/></Button></Space>
 </section>;
}
function Docs({lang}:{lang:Lang}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const [q,setQ]=useState("");
 const list=guides.filter(([vi,en,p])=>match(q,[vi,en,p]));
 return <section className="lab-public-page landing-container">
 <Heading kicker="DOCUMENTATION / DEVELOPERS" title={t("Trung tâm tài liệu","Documentation center")} description={t("Tài liệu kỹ thuật và hướng dẫn từ mã nguồn main đang phát triển; chưa phải bộ tài liệu stable đã nghiệm thu.","Technical guides from the development main branch; not yet a qualified stable documentation set.")}/>
 <div className="lab-filter-row"><Input allowClear prefix={<IconSearch/>} value={q} onChange={setQ} aria-label={t("Tìm tài liệu","Search documentation")} placeholder={t("Tìm tài liệu…","Search docs…")}/></div>
 <div className="lab-card-grid">{list.map(([vi,en,p])=><Card key={p} className="lab-doc-card"><IconBook/><h2>{t(vi,en)}</h2><p className="lab-muted">{p}</p><Button type="text" href={doc(lang==="en"&&p==="docs/mobile/README.vi.md"?"docs/mobile/README.en.md":p)}>{t("Đọc tài liệu","Read guide")} <IconLaunch/></Button></Card>)}</div>{!list.length&&<Empty/>}
 </section>;
}
function Community({lang,onDonate}:{lang:Lang;onDonate:()=>void}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 return <section className="lab-public-page landing-container"><Heading kicker="OPEN SOURCE / VIETNAM" title={t("Cộng đồng OpenVietGIS","OpenVietGIS community")} description={t("Cùng đóng góp mã nguồn, báo lỗi, tài liệu và tiện ích. Dự án độc lập phát triển vì cộng đồng.","Contribute code, issues, documentation and extensions to an independent open-source project.")}/><div className="lab-card-grid">{[[t("Mã nguồn","Source"),repository],[t("Gửi phản hồi","Issues"),repository+"/issues"],[t("Đóng góp","Contributing"),doc("CONTRIBUTING.md")],[t("Bảo mật","Security"),doc("SECURITY.md")]].map(([name,href])=><Card key={href}><IconGithub/><h2>{name}</h2><Button href={href} type="text">{t("Mở trên GitHub","Open on GitHub")} <IconLaunch/></Button></Card>)}</div><Card className="lab-wide-card"><div className="lab-banner-row"><div><h2>{t("Ủng hộ mã nguồn mở","Support open source")}</h2><p>{t("Đóng góp tự nguyện, không tạo quyền sở hữu hoặc truy cập.","Voluntary support grants no ownership or access rights.")}</p></div><Button icon={<IconHeart/>} type="primary" onClick={onDonate}>{t("Ủng hộ dự án","Donate")}</Button></div></Card></section>;
}
function Changelog({lang}:{lang:Lang}){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 return <section className="lab-public-page landing-container"><Heading kicker="RELEASE HISTORY" title={t("Lịch sử phiên bản","Changelog")} description={t("Theo dõi lịch sử main và các bản đóng gói có bằng chứng. Không tự gán phiên bản stable.","Follow main history and evidenced builds without inventing a stable release.")}/><Space wrap><Button type="primary" href={repository+"/commits/main"} icon={<IconGithub/>}>{t("Lịch sử mã nguồn","Source history")}</Button><Button href="/download/archive">{t("Lưu trữ phát hành","Release archive")}</Button></Space><div className="lab-release-list">{content.releases.filter(x=>validRelease(x)).map(r=><ReleaseCard key={r.platform+r.arch+r.channel+r.release_version} r={r} lang={lang}/>)}</div></section>;
}
const PluginMarketplace=lazy(()=>import("./PluginMarketplace").then(m=>({default:m.PluginMarketplace})));

export default function PublicPages({path,lang,onDonate}:{path:string;lang:Lang;onDonate:()=>void}){
 if(path==="/features")return <Features lang={lang}/>;
 if(path==="/download"||path==="/download/archive")return <Downloads key={path} lang={lang} archive={path.endsWith("/archive")}/>;
 if(path==="/docs")return <Docs lang={lang}/>;
 if(path==="/plugins")return <PluginMarketplace lang={lang}/>;
 if(path==="/community")return <Community lang={lang} onDonate={onDonate}/>;
 if(path==="/changelog")return <Changelog lang={lang}/>;
 return <section className="lab-public-page landing-container"><Empty description="404 · Page not found"/><Button href="/">{lang==="vi"?"Về trang chủ":"Back to home"}</Button></section>;
}
