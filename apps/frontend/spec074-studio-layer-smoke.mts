import {chromium} from '@playwright/test';
import assert from 'node:assert/strict';
import {preview} from 'vite';
const server=process.env.OVG_TEST_URL?null:await preview({build:{outDir:process.env.OVG_STUDIO_DIST??'dist'},preview:{host:'127.0.0.1',port:0,strictPort:true}});
const localOrigin=process.env.OVG_TEST_URL??'http://127.0.0.1:'+server.httpServer.address().port;
if(new URL(localOrigin).hostname!=='127.0.0.1')throw Error('Studio fixture requires loopback assets');
const browser=await chromium.launch({headless:true,executablePath:process.env.CHROMIUM_PATH||undefined,args:['--no-sandbox','--use-angle=swiftshader','--enable-unsafe-swiftshader']});
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}}),errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.route('http://tauri.localhost/**',async route=>{
   const url=new URL(route.request().url());
   await route.fulfill({response:await route.fetch({url:new URL(url.pathname+url.search,localOrigin).href})});
 });
 await page.addInitScript(()=>{const calls=[];window.__calls=calls;const ids=['p1','p2'];window.__TAURI__={core:{invoke:async(command,args={})=>{calls.push({command,args});switch(command){
 case 'desktop_capabilities':return {protocol_version:1,standalone:true,managed:false,cloud:false,local_tiles:true,transform:true,local_edit:true,viewport:true,raster_archive:false,native_window:false};
 case 'desktop_list':return ids.map(id=>({id}));case 'desktop_connected_status':return {managed:false,cloud:false,standalone_fallback:true,reason:'offline',plugin_catalog:'local'};
 case 'desktop_open':return {id:args.id,handle:'h-'+args.id};case 'desktop_close':return null;
 case 'desktop_list_layers':return args.handle==='h-p2'?Array.from({length:180},(_,i)=>({id:'l'+i,name:'Layer '+i,source_epsg:4326,source_table:null})):[];
 case 'desktop_open_layer':return {id:args.layer,handle:args.handle+'-'+args.layer};
 case 'desktop_project_state':return {version:1,revision:1,view:{lon:106.7,lat:11,zoom:5,bearing:0,pitch:0},active:'root',layers:[{id:'root',visible:true,style:{color:'#1976a3',opacity:.25}}]};
 case 'desktop_attribute_schema':return null;case 'desktop_attributes':{
   if(args.contains==='chậm'){
     return await new Promise(resolve=>{window.__finishPendingAttributes=()=>resolve({generation:'3',rows:[{id:'stale',fid:'8',revision:'1',attributes:{Ten:'Kết quả cũ'}}],next:null})});
   }
   if(args.contains==='kiểm trang'){
     const start=Number(args.after);
     if(start && window.__invalidateTableCursor){window.__invalidateTableCursor=false;throw "STALE_REVISION"}
     return {generation:'3',rows:Array.from({length:start===0?100:1},(_,index)=>{
       const fid=String(start+index+1);return {id:'doi-tuong-'+fid,fid,revision:'1',attributes:{Ten:'Điểm '+fid}};
     }),next:start===0?'100':null};
   }
   return {generation:'0',rows:[{id:'snap-fixture',fid:'1',revision:'1',attributes:{Ten:'Vườn A',SoLuong:25,HoatDong:false}}],next:null};
 }case 'desktop_save_project_state':return {...args.state,revision:args.state.revision+1};case 'desktop_viewport':return Array.from(new TextEncoder().encode(JSON.stringify({generation:'0',data:{type:'FeatureCollection',features:[{type:"Feature",id:"snap-fixture",geometry:{type:"Point",coordinates:[106.7,11]},properties:{}}]},truncated:false})));
 case 'desktop_photo_previews':return [];case 'desktop_photo_dataset':return null;case 'desktop_edit':return null;case 'desktop_history':return true;case 'desktop_generation':return '0';default:throw Error('Unexpected mock '+command);}}}}});
 await page.goto('http://tauri.localhost/');await page.locator('.studio-recent button').first().click();await page.locator('.studio-document-body:not([hidden]) .studio-project-frame').waitFor();await page.locator('.studio-document-body:not([hidden]) canvas.maplibregl-canvas').waitFor();
 const active=page.locator('.studio-document-body:not([hidden])');const map=active.locator('.studio-dock-map');
 const measure=async()=>await active.evaluate(el=>{const box=el.getBoundingClientRect(),m=el.querySelector('.studio-dock-map').getBoundingClientRect();return {width:box.width,height:box.height,mapWidth:m.width,mapHeight:m.height,inside:m.left>=box.left-2&&m.right<=box.right+2&&m.top>=box.top-2&&m.bottom<=box.bottom+2,overflow:document.documentElement.scrollWidth>innerWidth}});
 for(const [width,height] of [[1440,900],[780,500],[1100,650],[1680,900],[860,550],[1280,800]]){await page.setViewportSize({width,height});await page.waitForTimeout(500);const r=await measure();assert.ok(r.inside&&!r.overflow&&r.mapWidth>=300&&r.mapHeight>=150,JSON.stringify({width,height,...r}));const menu=page.getByTestId('gis-ribbon');assert.equal(await menu.count(),1);const trigger=menu.getByRole('button',{name:'Dự án',exact:true});await trigger.click();const popup=page.getByRole('region',{name:'Menu Dự án',exact:true});await popup.waitFor();const hit=await popup.evaluate(el=>{const r=el.getBoundingClientRect();return el.contains(document.elementFromPoint(r.left+8,r.top+8))});assert.equal(hit,true,'menu is clipped');await page.keyboard.press('Escape');assert.equal(await popup.count(),0);assert.ok(await trigger.evaluate(el=>el===document.activeElement));}
 const sash=active.locator('.dv-sash[role=separator][aria-orientation=vertical]').first();await sash.waitFor();const b=await sash.boundingBox();const before=(await map.boundingBox()).width;await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2-70,b.y+b.height/2,{steps:8});await page.mouse.up();await page.waitForTimeout(350);await page.waitForFunction(({before})=>Math.abs(document.querySelector('.studio-document-body:not([hidden]) .studio-dock-map').getBoundingClientRect().width-before)>10,{before},{timeout:4000});assert.ok((await measure()).inside);
 await active.getByLabel('Lọc lớp theo tên',{exact:true}).fill('không tồn tại');assert.equal(await active.getByRole('treeitem').count(),0);await active.getByLabel('Lọc lớp theo tên',{exact:true}).fill('');await active.getByText('Ký hiệu đơn',{exact:true}).click();const editor=active.getByRole('form',{name:'Symbol editor'});await editor.getByLabel('Symbol size').fill('12');await editor.getByLabel('Stroke color').fill('#123456');await editor.getByRole('button',{name:'Apply symbol'}).click();await active.getByText('Cấu hình lớp chưa lưu',{exact:true}).waitFor();await active.getByRole('button',{name:'Lưu cấu hình dự án',exact:true}).click();await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_save_project_state'));const saved=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_save_project_state').args);assert.equal(saved.expected,1);assert.equal(saved.state.layers[0].style.size,12);assert.equal(saved.state.layers[0].style.stroke,'#123456');await active.getByText('Cấu hình lớp chưa lưu',{exact:true}).waitFor({state:'hidden'});await active.getByText('Ký hiệu đơn',{exact:true}).click();await page.getByRole('button',{name:'Bảng thuộc tính',exact:true}).last().click();await active.getByRole('columnheader',{name:'SoLuong',exact:true}).waitFor();assert.equal(await active.getByRole('cell',{name:'false',exact:true}).count(),1);const attributeTable=active.locator('section.studio-attributes');
 const search=attributeTable.getByRole('textbox',{name:'Lọc bảng thuộc tính'});
 assert.equal(await attributeTable.getByRole('cell',{name:'snap-fixture',exact:true}).evaluate(el=>getComputedStyle(el).position),'sticky');
 await search.fill('chậm');
 await page.waitForFunction(()=>typeof window.__finishPendingAttributes==='function');
 await search.fill('kiểm trang');
 await attributeTable.getByRole('cell',{name:'Điểm 100',exact:true}).waitFor();
 await page.evaluate(()=>window.__finishPendingAttributes());
 await attributeTable.getByRole('button',{name:'Trang sau ›'}).click();
 await attributeTable.getByRole('cell',{name:'Điểm 101',exact:true}).waitFor();
 assert.equal(await attributeTable.getByRole('button',{name:'Trang sau ›'}).isDisabled(),true);
 await attributeTable.getByRole('button',{name:'‹ Trang trước'}).click();
 await attributeTable.getByRole('cell',{name:'Điểm 1',exact:true}).waitFor();
 assert.equal(await attributeTable.getByRole('button',{name:'‹ Trang trước'}).isDisabled(),true);
 await attributeTable.getByRole('button',{name:'Trang sau ›'}).click();
 await attributeTable.getByRole('cell',{name:'Điểm 101',exact:true}).waitFor();
 await attributeTable.getByRole('button',{name:'Trang đầu',exact:true}).click();
 await attributeTable.getByRole('cell',{name:'Điểm 1',exact:true}).waitFor();
 await page.evaluate(()=>{window.__invalidateTableCursor=true});
 await attributeTable.getByRole('button',{name:'Trang sau ›'}).click();
 await page.waitForFunction(()=>window.__invalidateTableCursor===false);
 await attributeTable.getByRole('cell',{name:'Điểm 1',exact:true}).waitFor();
 assert.equal(await attributeTable.getByRole('button',{name:'‹ Trang trước'}).isDisabled(),true);
 await search.clear();
 await attributeTable.getByRole('cell',{name:'Vườn A',exact:true}).waitFor();
 console.log('PASS native attribute table paging, filter reset and delayed response isolation');
 console.log('PASS searchable layers, shared symbol editor revisioned save and attribute columns');
 await active.getByText('Ký hiệu đơn',{exact:true}).click();
 await editor.getByLabel('Symbol size').fill('14');
 await editor.getByRole('button',{name:'Apply symbol'}).click();
 const transition=page.getByRole('dialog',{name:'Thay đổi chưa lưu'});
 const home=page.getByRole('button',{name:'＋ Dự án',exact:true});
 await home.click();
 await transition.waitFor();
 await transition.getByRole('button',{name:'Hủy',exact:true}).click();
 await active.getByText('Cấu hình lớp chưa lưu',{exact:true}).waitFor();
 await home.click();
 await transition.getByRole('button',{name:'Bỏ thay đổi',exact:true}).click();
 await page.locator('.studio-recent button').first().click();
 await active.getByText('Cấu hình lớp chưa lưu',{exact:true}).waitFor({state:'hidden'});
 assert.equal(await editor.getByLabel('Symbol size').inputValue(),'12');
 assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.command==='desktop_save_project_state').length),1);
 await active.getByText('Ký hiệu đơn',{exact:true}).click();
 console.log('PASS Studio protects unsaved layer configuration and restores saved style on discard');
 const canvas=active.locator('canvas.maplibregl-canvas');await page.getByRole('button',{name:'Snap',exact:true}).click();await page.getByLabel('Chế độ snapping').selectOption('vertex');await page.getByRole('button',{name:'Vẽ điểm',exact:true}).click();await page.waitForTimeout(700);const box=await canvas.boundingBox();await page.mouse.click(box.x+box.width/2+4,box.y+box.height/2+2);await page.getByRole('button',{name:'Ghi đối tượng',exact:true}).click();await page.getByRole('dialog',{name:'Tạo đối tượng GIS'}).getByRole('button',{name:'Tạo đối tượng',exact:true}).click();await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_edit'));const edit=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_edit').args.edit);assert.deepEqual(edit.xy,[106.7,11]);
 await page.getByRole('button',{name:'Vẽ đường',exact:true}).click();await page.mouse.click(box.x+box.width/2+20,box.y+box.height/2+20);page.once('dialog',d=>d.dismiss());await page.getByRole('button',{name:'Vẽ vùng',exact:true}).click();assert.equal(await page.getByRole('button',{name:'Vẽ đường',exact:true}).getAttribute('aria-pressed'),'true');await page.getByRole('button',{name:'Hủy bản nháp',exact:true}).click();console.log('PASS canonical snapping in actual Studio renderer and draft discard guard');
 await page.getByRole('button',{name:'＋ Dự án',exact:true}).click();await page.locator('.studio-recent button').nth(1).click();await page.waitForTimeout(600);assert.equal(await page.locator('.studio-document-body').count(),2);await page.evaluate(()=>{window.__calls.length=0;window.dispatchEvent(new CustomEvent('ovg:studio-command',{detail:{id:'edit.undo',projectId:'p2'}}))});await page.waitForTimeout(300);const history=await page.evaluate(()=>window.__calls.filter(x=>x.command==='desktop_history'));assert.deepEqual(history.map(x=>x.args.handle),['h-p2']);assert.deepEqual(errors,[]);
 console.log('PASS desktop application: six window sizes, menu visibility, pointer sash resize, two-project command isolation');
 const tree=active.getByRole('tree',{name:'Lớp dự án'});
 const root=tree.locator('[data-layer-id="root"] .qgis-layer-name');
 await root.waitFor();
 assert.ok(await tree.getByRole('treeitem').count()<100,'large catalog rendered outside the viewport');
 await root.press('End');
 const last=tree.locator('[data-layer-id="l179"] .qgis-layer-name');
 await page.waitForFunction(()=>document.activeElement?.closest('[data-layer-id]')?.getAttribute('data-layer-id')==='l179');
 assert.equal(await last.getAttribute('aria-pressed'),'true');
 await last.press('Home');
 await page.waitForFunction(()=>document.activeElement?.closest('[data-layer-id]')?.getAttribute('data-layer-id')==='root');
 await active.getByLabel('Lọc lớp theo tên',{exact:true}).fill('Layer 179');
 assert.equal(await tree.getByRole('treeitem').count(),1);
 await last.waitFor();
 assert.deepEqual(errors,[]);
 console.log('PASS bounded local layer tree and keyboard navigation across offscreen rows');
}finally{await browser.close();server?.httpServer.close();server?.httpServer.closeAllConnections?.();server?.httpServer.unref();}
