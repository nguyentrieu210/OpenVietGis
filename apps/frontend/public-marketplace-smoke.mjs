import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {readFile,stat} from "node:fs/promises";
import {resolve,extname,sep,join} from "node:path";
import {tmpdir} from "node:os";

const origin=(process.env.OVG_AUTH_TEST_ORIGIN||"https://openvietgis.cloud").replace(/\/$/,"");
const root=process.env.OVG_CANDIDATE_DIST&&resolve(process.env.OVG_CANDIDATE_DIST);
const fixtureOnly=process.env.OVG_MARKET_FIXTURE_ONLY==="1";
const types={".html":"text/html",".js":"text/javascript",".css":"text/css",".webp":"image/webp",".png":"image/png",".svg":"image/svg+xml",".ico":"image/x-icon",".woff2":"font/woff2"};
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--disable-dev-shm-usage"]});
try {
  for(const width of [390,1440]){
    const page=await browser.newPage({viewport:{width,height:900},serviceWorkers:"block"}),errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    let fixture=false,webEnabled=false,denyV2=false;
    await page.route(origin+"/**",async route=>{
      const u=new URL(route.request().url());
      if((fixture||fixtureOnly)&&u.pathname==="/api/v1/marketplace/catalog"){
        return route.fulfill({json:{items:fixture?[{publisher_id:"fixture",publisher_name:"Fixture publisher",signature:"fixture-only",manifest:{extension_key:"partner_fixture",version:"1.0.0",display_name:"Fixture GIS",description:"Synthetic test only",permissions:["fixture.inspect"],capabilities:["map_view"],api_compatibility:"1.x"}}]:[]}});
      }
      if((fixture||fixtureOnly)&&u.pathname==="/api/v1/marketplace/v2/catalog"){
        if(denyV2)return route.fulfill({status:503,json:{detail:"Test outage"}});
        return route.fulfill({json:{items:fixture?[{envelope:{extension_key:"fixture_v2",publisher_id:"fixture",version:"2.0.0",host_api_range:"1.x",platforms:["web"],permissions:["read"]},release_digest:"fixture-only",license_required:true,runtime_available:false}]:[],profile:"metadata_only",web_read_only_enabled:webEnabled}});
      }
      if(!root||u.pathname.startsWith("/api/"))return route.continue();
      const file=resolve(root,"."+(["/","/plugins"].includes(u.pathname)?"/index.html":u.pathname));
      if(file.startsWith(root+sep)&&(await stat(file).catch(()=>null))?.isFile())return route.fulfill({contentType:types[extname(file)]||"application/octet-stream",body:await readFile(file)});
      return route.continue();
    });
    const cards=page.locator(".lab-plugin-card");
    const choose=async(label,option)=>{
      await page.getByLabel(label,{exact:true}).click();
      await page.getByRole("option",{name:option,exact:true}).click();
    };
    await page.goto(origin+"/");
    await page.locator(".landing-header").waitFor();
    await page.evaluate(()=>window.__pluginSpa="same");
    if(width<1020){
      await page.getByRole("button",{name:"Menu điều hướng"}).click();
      await page.locator('#landing-mobile-nav a[href="/plugins"]').click();
    }else{
      await page.locator('a[href="/plugins"]:visible').first().click();
    }
    await page.getByRole("heading",{name:"Plugin Marketplace",exact:true}).waitFor();
    assert.equal(new URL(page.url()).pathname,"/plugins");
    assert.equal(await page.evaluate(()=>window.__pluginSpa),"same");
    assert.equal(await page.locator(".landing-header").count(),1);
    assert.equal(await page.locator(".landing-footer").count(),1);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
    await page.getByRole("heading",{name:"Quản lý và đánh số nhà",exact:true}).waitFor();
    await page.waitForFunction(()=>!document.querySelector("#marketplace-title")?.parentElement?.parentElement?.querySelector(".arco-spin"));
    assert.equal(await page.getByText("Danh mục máy chủ chưa đầy đủ").count(),0);
    await choose("Loại plugin","Plugin chính thức");
    assert.equal(await cards.count(),1);
    await page.getByLabel("Tìm plugin").fill("so nha");
    assert.equal(await cards.count(),1);
    await page.getByLabel("Tìm plugin").fill("");
    await choose("Loại plugin","Tất cả");
    const names=await cards.locator("h2").allTextContents();
    await choose("Sắp xếp","Z–A");
    assert.deepEqual(await cards.locator("h2").allTextContents(),[...names].reverse());
    await page.screenshot({path:join(tmpdir(),"ovg-plugins-"+width+".jpg"),type:"jpeg",quality:65});
    await page.goBack();await page.getByRole("heading",{name:"Plugin Marketplace",exact:true}).waitFor({state:"hidden"});
    fixture=true;
    await page.goForward();
    await page.getByRole("heading",{name:"Fixture GIS",exact:true}).waitFor();
    const partner=cards.filter({has:page.getByRole("heading",{name:"Fixture GIS"})});
    await partner.locator("summary").click();await partner.getByText("fixture.inspect",{exact:true}).waitFor();
    await partner.getByText("Vùng bản đồ",{exact:true}).waitFor();
    assert.equal(await partner.getByRole("link").getAttribute("href"),"/app");
    await page.getByLabel("Tìm plugin").fill("Fixture GIS");assert.equal(await cards.count(),1);
    await page.getByLabel("Tìm plugin").fill("not found");await page.getByText("Không tìm thấy plugin",{exact:true}).waitFor();
    await page.getByRole("button",{name:"Xóa bộ lọc"}).click();
    await choose("Loại plugin","Plugin v2");
    assert.equal(await cards.count(),1);
    await cards.getByText("Chỉ xem metadata · runtime chưa bật").waitFor();assert.equal(await cards.getByRole("link").count(),0);
    await cards.locator("summary").click();await cards.getByText("Yêu cầu giấy phép",{exact:true}).waitFor();
    await cards.getByText("API 1.x",{exact:true}).waitFor();
    await page.locator(".landing-language").click();await page.getByLabel("Search plugins").waitFor();
    assert.equal(await page.evaluate(()=>window.__pluginSpa),"same");
    webEnabled=true;denyV2=true;
    await page.goto(origin+"/?marketplace=1");await page.getByText("Server catalog incomplete").waitFor();
    assert.equal(new URL(page.url()).pathname,"/plugins");await page.getByRole("heading",{name:"Fixture GIS"}).waitFor();
    denyV2=false;await page.getByRole("button",{name:"Retry",exact:true}).click();
    await page.getByRole("link",{name:"View in GIS Studio"}).waitFor();
    assert.deepEqual(errors,[]);
    console.log("PASS",width,"px: catalog, history, aliases, sorting, grants, partial error, retry, host availability, language and compatibility route");
    await page.close();
  }
}finally{await browser.close()}
