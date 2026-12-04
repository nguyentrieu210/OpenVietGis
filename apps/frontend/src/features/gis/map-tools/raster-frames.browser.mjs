import {expect} from "@playwright/test";
import {inflateSync} from "node:zlib";

// A 1 px screenshot has no neighbouring scanline or pixel. Every PNG filter
// therefore preserves the first RGB triple, including in software WebGL.
export function colorOfPixel(png){
  const chunks=[];
  for(let p=8;p+12<=png.length;){
    const n=png.readUInt32BE(p);
    if(png.toString("ascii",p+4,p+8)==="IDAT")chunks.push(png.subarray(p+8,p+8+n));
    p+=n+12;
  }
  return inflateSync(Buffer.concat(chunks)).subarray(1,4);
}

export async function verifyRasterFrames(page,tools){
  const base=new URL(page.url()).pathname.replace("/app/","/api/v1/").replace(/\/spatial$/,"")+"/raster/layers";
  const grids=[0,1].map(i=>({id:"00000000-0000-4000-8000-00000000001"+i,name:"DEM "+i,method:"elevation",
    width:1,height:1,bands:1,epsg:4326,bounds:[105,15,107,17],maxzoom:15,tile_count:1,byte_size:123,
    legend:[5,5],stats:{valid:1,nodata:0,min:5,max:5,mean:5,std:0}}));
  const tiles=await page.evaluate(()=>["#fa1000","#000cfa"].map(fill=>{
    const c=document.createElement("canvas");c.width=c.height=256;
    const context=c.getContext("2d");context.fillStyle=fill;context.fillRect(0,0,256,256);
    return c.toDataURL().split(",")[1];
  }));
  const pattern="**"+base+"**";
  await page.route(pattern,route=>{
    const path=new URL(route.request().url()).pathname;
    if(path===base)return route.fulfill({json:{items:grids}});
    const i=grids.findIndex(r=>path.startsWith(base+"/"+r.id+"/tiles/"));
    return i<0?route.fulfill({status:404}):route.fulfill({contentType:"image/png",body:Buffer.from(tiles[i],"base64")});
  });
  async function renderedColor(){
    const canvas=tools.locator(".ovg-secondary-canvas canvas");
    await canvas.scrollIntoViewIfNeeded();
    const b=await canvas.boundingBox();
    const rgb=colorOfPixel(await page.screenshot({clip:{x:Math.floor(b.x+b.width/2),y:Math.floor(b.y+b.height/2),width:1,height:1},scale:"css"}));
    return rgb[0]>rgb[2]+100?"red":rgb[2]>rgb[0]+100?"blue":"other";
  }
  try{
    await tools.getByRole("button",{name:"Tải danh mục chuỗi raster"}).click();
    await tools.getByLabel("Loại dữ liệu").selectOption("raster");
    for(let i=0;i<2;i++){
      await tools.getByRole("button",{name:/Khung raster/}).click();
      await tools.getByLabel("Raster "+(i+1),{exact:true}).selectOption(grids[i].id);
      await tools.getByLabel("UTC "+(i+1),{exact:true}).fill("2026-12-0"+(i+1)+"T10:00:00Z");
    }
    await expect.poll(renderedColor).toBe("red");
    await tools.getByRole("slider",{name:"Khung raster UTC"}).press("ArrowRight");
    await expect.poll(renderedColor).toBe("blue");
    await expect(tools.locator("output")).toContainText("DEM 1");
  }finally{await page.unroute(pattern);}
}
