import assert from "node:assert/strict";
import {expect} from "@playwright/test";
import {colorOfPixel} from "../src/features/gis/map-tools/raster-frames.browser.mjs";

export async function verifyProjectBridges(page,{actor,root}){
  const origin=new URL(page.url()).origin;
  const routes=[];
  async function intercept(pattern,fn){await page.route(pattern,fn);routes.push([pattern,fn]);}
  const open=async(menu,name)=>{
    await page.locator("#desk-trigger-"+menu).click();
    await page.locator("#desk-menu-"+menu).getByRole("button",{name,exact:typeof name==="string"}).click();
  };
  const close=async(name)=>page.getByRole("button",{name:"Đóng "+name,exact:true}).click();
  let pending={id:"view1",method:"map_view",params:{},expires_in:60}, acknowledgement;
  try{
    await intercept("**/api/v1/developer/marketplace/**",route=>{
      const path=new URL(route.request().url()).pathname;
      return route.fulfill({json:path.endsWith("/me") ? {user_id:actor,can_review:false,publisher:null,submissions:[],quota:2} : {items:[],next_offset:null}});
    });
    await open("plugins",/plugin|tiện ích|mở rộng/i);
    await page.getByRole("button",{name:"Publisher / Developer Portal"}).click();
    await expect(page.getByRole("heading",{name:"Gói plugin declarative v2"})).toBeVisible();
    await expect(page.getByRole("button",{name:"Duyệt Marketplace"})).toHaveCount(0);
    await page.getByRole("button",{name:"Developer Portal · API"}).click();
    await expect(page.getByText("3. Gọi API từ hệ thống khác")).toBeVisible();
    await close("Quản lý plugin");
    await intercept("**/.well-known/oauth-protected-resource/mcp",r=>r.fulfill({json:{resource:origin+"/mcp",authorization_servers:[origin+"/auth/v1/"]}}));
    await intercept("**/ai-copilot/**",async route=>{
      const request=route.request(),p=new URL(request.url()).pathname;
      if(p==="/ai-copilot/sessions"){
        assert.equal(request.postDataJSON().project_id,root.split("/").at(-1));
        return route.fulfill({json:{session_id:"demo",browser_token:"fixture-bridge",expires_in:180}});
      }
      assert.equal(request.headers()["x-ovg-bridge"],"fixture-bridge");
      if(p.endsWith("/poll")){const command=pending;pending=null;return route.fulfill({json:{command}});}
      if(p.endsWith("/prepare"))return route.fulfill({json:{authorized:true,expires_in:45}});
      if(p.endsWith("/ack"))acknowledgement=request.postDataJSON();
      return route.fulfill({json:{accepted:true}});
    });
    await open("ai","Trợ lý AI / MCP");
    await page.getByRole("button",{name:"Mở Copilot với bản đồ hiện tại"}).click();
    await page.locator('[data-ai="connect"]').click();
    await expect(page.locator('[data-ai="accept"]')).toBeVisible();
    assert.equal(acknowledgement,undefined);
    await page.locator('[data-ai="accept"]').click();
    await expect.poll(()=>acknowledgement?.ok).toBe(true);
    assert.equal(acknowledgement.result.crs,"EPSG:4326");
    assert.equal(acknowledgement.result.zoom,15);
    await close("Trợ lý AI / MCP");
    let peerSocket,shared;
    await intercept("**"+root+"/collaboration/**",route=>{
      const path=new URL(route.request().url()).pathname;
      if(path.endsWith("/events"))return route.fulfill({contentType:"text/event-stream",body:": fixture\n\n"});
      if(path.endsWith("/comment-pins"))return route.fulfill({json:{items:[
        {source_id:"source",feature_id:"C",longitude:106,latitude:16,comment_count:3},
        {source_id:"unreadable",feature_id:"other",longitude:106,latitude:16,comment_count:4}]}});
      if(path.endsWith("/comments")){
        const params=new URL(route.request().url()).searchParams;
        if(params.get("feature_id")==="C" && params.get("source_id")==="source")return route.fulfill({json:{items:[
          {id:"note",source_id:"source",feature_id:"C",author_name:"Mai",body:"Kiểm tra tim tuyến",created_at:"2026-12-04T00:00:00Z"}]}});
      }
      if(path.endsWith("/tasks"))return route.fulfill({json:{items:[{id:"task01",title:"Kiểm tra ranh",
        description:"",status:"todo",priority:"normal",due_date:null,revision:1,longitude:106,latitude:16,
        source_id:"source",feature_id:"A",assignee_name:"Mai",assignee_id:"other",creator_name:"Mai",creator_id:"other"}]}});
      return route.fulfill({json:{items:[]}});
    });
    await page.routeWebSocket("**/collaboration/presence",socket=>{
      peerSocket=socket;
      socket.onMessage(message=>{shared=JSON.parse(message);});
      socket.send(JSON.stringify({type:"presence",self_id:"self",users:[
        {id:"self",actor,name:"Tôi"},{id:"peer",actor:"other",name:"Mai",view:[105,15,12,0,0],cursor:[106,16],color:"#aabbcc"}]}));
    });
    await open("services","Cộng tác");
    await page.getByRole("button",{name:"Công việc",exact:true}).click();
    await page.getByRole("checkbox",{name:"Hiện ghim công việc trên bản đồ"}).check();
    await page.getByRole("button",{name:"Đến vị trí công việc"}).click();
    const canvas=page.locator(".desk-map-host canvas").first();
    async function clickRenderedPin(rgb){
      let x,y;
      await expect.poll(async()=>{
        const box=await canvas.boundingBox();
        x=Math.floor(box.x+box.width/2+5);y=Math.floor(box.y+box.height/2+2);
        const pixel=colorOfPixel(await page.screenshot({clip:{x,y,width:1,height:1},scale:"css"}));
        return rgb.every((v,i)=>Math.abs(pixel[i]-v)<6);
      },{timeout:15000}).toBe(true);
      await page.mouse.click(x,y);
    }
    await page.getByRole("button",{name:"Đến vị trí công việc"}).evaluate(el=>el.blur());
    await clickRenderedPin([43,123,208]);
    await expect(page.locator("[data-task-location]")).toBeFocused();
    await page.getByRole("button",{name:"Bình luận",exact:true}).click();
    await page.getByRole("checkbox",{name:"Hiện ghim bình luận trên bản đồ"}).check();
    await expect(page.getByLabel("Mở ghim bình luận").locator("option")).toHaveCount(2);
    await clickRenderedPin([37,99,235]);
    await expect(page.getByText("Kiểm tra tim tuyến",{exact:true})).toBeVisible();
    await page.getByRole("button",{name:"Trực tuyến",exact:true}).click();
    await page.getByRole("button",{name:"Tham gia danh sách trực tuyến"}).click();
    await expect(page.getByRole("button",{name:"Đến góc nhìn"})).toBeVisible();
    assert.ok(peerSocket);
    assert.equal(shared,undefined);
    await page.getByRole("button",{name:"Chia sẻ góc nhìn hiện tại"}).click();
    await expect.poll(()=>shared?.view?.[2]).toBe(15);
    await page.getByRole("button",{name:"Đến góc nhìn"}).click();
    await expect(page.locator(".ovg-workbench-camera-control input").first()).toHaveValue("12.00");
    await close("Cộng tác");
  } finally {
    for(const [pattern,handler] of routes)await page.unroute(pattern,handler);
  }
}
