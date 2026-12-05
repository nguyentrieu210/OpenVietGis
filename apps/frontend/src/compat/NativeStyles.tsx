import {useInsertionEffect} from "react";
import base from "../style.css?url";
import design from "../design-system.css?url";
import platform from "../workbenches/features/platform/platform.css?url";

const styles=[base,design,platform];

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
