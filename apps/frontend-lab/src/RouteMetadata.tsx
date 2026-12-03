import {useEffect} from "react";
import {useLocation} from "react-router-dom";
import {publicCanonical} from "./route-policy";

const names:Record<string,readonly [string,string]>={
 "/features":["Tính năng","Features"],"/download":["Tải xuống","Downloads"],
 "/download/archive":["Lịch sử phát hành","Release history"],"/docs":["Tài liệu","Documentation"],
 "/plugins":["Plugin Marketplace","Plugin Marketplace"],"/community":["Cộng đồng","Community"],
 "/changelog":["Lịch sử thay đổi","Changelog"],"/login":["Đăng nhập","Sign in"],
 "/register":["Đăng ký","Register"],"/forgot-password":["Quên mật khẩu","Password recovery"],
 "/app":["Không gian làm việc","Workspace"],"/app/home":["Tổng quan","Overview"],
 "/app/projects":["Dự án","Projects"],"/app/organizations":["Tổ chức","Organizations"],
 "/app/admin":["Quản trị","Administration"],"/app/settings":["Cài đặt","Settings"],"/app/account":["Tài khoản","Account"]
};
function setMeta(attribute:"name"|"property",key:string,content:string){
 let meta=document.head.querySelector<HTMLMetaElement>(`meta[${attribute}="${key}"]`);
 if(!meta){meta=document.createElement("meta");meta.setAttribute(attribute,key);document.head.append(meta);}
 meta.content=content;
}
export function RouteMetadata({locale,publicPage}:{locale:"vi"|"en";publicPage:boolean}){
 const {pathname}=useLocation();
 useEffect(()=>{
   const path=pathname.replace(/\/$/,"")||"/";
   const name=names[path]?.[locale==="vi"?0:1];
   const title=(name?name+" · ":"")+"OpenVietGIS";
   const description=locale==="vi"?"Nền tảng GIS mã nguồn mở cho GIS, CAD, 3D, AI và plugin.":"Open-source geospatial platform for GIS, CAD, 3D, AI and plugins.";
   const url=publicCanonical(window.location.origin,path,import.meta.env.PROD,publicPage);
   document.title=title;
   setMeta("name","description",description);
   setMeta("name","robots",url?"index,follow":"noindex,nofollow");
   if(!url)return;
   const link=document.createElement("link");link.rel="canonical";link.href=url;document.head.append(link);
   for(const [key,value] of Object.entries({"og:title":title,"og:description":description,"og:type":"website","og:url":url,"og:image":new URL("/brand/ovg-icon-512.png",url).href}))setMeta("property",key,value);
   return ()=>{link.remove();for(const key of ["title","description","type","url","image"])document.head.querySelector(`meta[property="og:${key}"]`)?.remove();};
 },[pathname,locale,publicPage]);
 return null;
}
