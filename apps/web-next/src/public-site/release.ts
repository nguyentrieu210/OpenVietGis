import content from "./content.json";
export const repository = "https://github.com/nguyentrieu210/OpenVietGis";
export const publicPaths = ["/features", "/download", "/download/archive", "/docs", "/plugins", "/community", "/changelog"] as const;
export type Lang = "vi" | "en";
export type Release = Omit<typeof content.releases[number], "sha256"|"size_bytes"> & {sha256:string|null;size_bytes:number|null};
export const platforms = [{id:"windows",label:"Windows",arch:["x64","ARM64"]},{id:"linux",label:"Linux",arch:["x64","ARM64"]},{id:"macos",label:"macOS",arch:["Intel","Apple Silicon"]},{id:"android",label:"Android",arch:["ARM64"]},{id:"ios",label:"iOS",arch:["ARM64"]}] as const;
export function isPublicPath(path:string){return publicPaths.some(p=>p===path.replace(/\/$/,""))}
export function validRelease(r:Release, now=Date.now()):boolean {
 if(!/^[a-f0-9]{40}$/.test(r.source_sha)||!r.release_version||!Number.isFinite(Date.parse(r.published_at))||Date.parse(r.published_at)>now)return false;
 if(!platforms.some(p=>p.id===r.platform&&p.arch.some(a=>a===r.arch)))return false;
 if(!r.download_url.startsWith(repository+"/"))return false;
 if(r.channel==="stable")return r.verification_status==="accepted"&&r.signature_status==="signed"&&typeof r.size_bytes==="number"&&Number(r.size_bytes)>0&&typeof r.sha256==="string"&&/^[a-f0-9]{64}$/.test(r.sha256);
 return r.channel==="preview"&&r.verification_status==="packaged"&&Number.isFinite(Date.parse(r.expires_at))&&Date.parse(r.expires_at)>now&&Number(r.archive_size_bytes)>0&&/^[a-f0-9]{64}$/.test(r.archive_sha256);
}
export function selectReleases(platform:string,arch:string,channel:string,now=Date.now()){return content.releases.filter(r=>r.platform===platform&&r.arch===arch&&r.channel===channel&&validRelease(r,now)).sort((a,b)=>Date.parse(b.published_at)-Date.parse(a.published_at))}
export {content};
