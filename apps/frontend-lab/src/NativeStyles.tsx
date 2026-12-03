import {useInsertionEffect} from "react";
import base from "../../web-next/src/style.css?url";
import design from "../../web-next/src/design-system.css?url";
import tokens from "../../web-next/src/workbenches/ui/tokens.css?url";
import platform from "../../web-next/src/workbenches/features/platform/platform.css?url";

const styles=[base,design,tokens,platform];

export default function NativeStyles(){
 useInsertionEffect(()=>{
   const first=document.head.querySelector("style, link[rel='stylesheet']");
   const links=styles.map(href=>{
     const link=document.createElement("link");
     link.rel="stylesheet";link.href=href;
     document.head.insertBefore(link,first);
     return link;
   });
   return ()=>{for(const link of links)link.remove();};
 },[]);
 return null;
}
