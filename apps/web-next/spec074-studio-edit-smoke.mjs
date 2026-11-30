import {chromium} from '@playwright/test';
import assert from 'node:assert/strict';
import {preview} from 'vite';
const server=await preview({build:{outDir:process.env.OVG_STUDIO_DIST??'dist'},preview:{host:'127.0.0.1',port:0,strictPort:true}});
const browser=await chromium.launch({headless:true,args:['--no-sandbox','--use-angle=swiftshader','--enable-unsafe-swiftshader']});
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}}),errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.addInitScript(()=>{const calls=[],layers=[];window.__calls=calls;const ids=['p1','p2'];window.__TAURI__={core:{invoke:async(command,args={})=>{calls.push({command,args});switch(command){
 case 'desktop_capabilities':return {protocol_version:1,standalone:true,managed:false,cloud:false,local_tiles:true,transform:true,local_edit:true,viewport:true,raster_archive:false,native_window:false};
 case 'desktop_list':return ids.map(id=>({id}));case 'desktop_connected_status':return {managed:false,cloud:false,standalone_fallback:true,reason:'offline',plugin_catalog:'local'};
 case 'desktop_open':return {id:args.id,handle:'h-'+args.id};case 'desktop_close':return null;case 'desktop_list_layers':return layers;
 case 'desktop_inspect_gpkg':return {id:'source',layers:['elevation','draft','survey'].map(table=>({table,column:'geom',epsg:4326,z:table==='elevation'?1:0,m:0}))};
 case 'desktop_create_layer':{const layer={id:'layer1',name:args.name,source_table:args.table,source_epsg:4326};layers.push(layer);return layer;}
 case 'desktop_open_layer':return {id:'p1',handle:'h-'+args.layer};
 case 'desktop_export':return true;
 case 'desktop_project_state':return {version:1,revision:1,view:{lon:106.7,lat:11,zoom:5,bearing:0,pitch:0},active:'root',layers:[{id:'root',visible:true,style:{color:'#1976a3',opacity:.25}}]};
 case 'desktop_attributes':return {generation:'0',rows:[],next:null};case 'desktop_viewport':return Array.from(new TextEncoder().encode(JSON.stringify({generation:'0',data:{type:'FeatureCollection',features:[{type:"Feature",id:"snap-fixture",geometry:{type:"Point",coordinates:[106.7,11]},properties:{}}]},truncated:false})));
 case 'desktop_photo_previews':return [];case 'desktop_photo_dataset':return null;case 'desktop_edit':return null;case 'desktop_history':return true;case 'desktop_generation':return '0';default:throw Error('Unexpected mock '+command);}}}}});
 await page.goto('http://127.0.0.1:'+server.httpServer.address().port+'/');await page.locator('.studio-recent button').first().click();await page.locator('.studio-document-body:not([hidden]) .studio-project-frame').waitFor();await page.locator('.studio-document-body:not([hidden]) canvas.maplibregl-canvas').waitFor();
 const active=page.locator('.studio-document-body:not([hidden])');const map=active.locator('.studio-dock-map');
 assert.equal(await active.locator('.studio-attribute-host').count(),0);
 const scale=active.getByRole('combobox',{name:'Tỷ lệ bản đồ'});
 await page.waitForFunction(()=>document.querySelector('input[aria-label="Tỷ lệ bản đồ"]')?.value.startsWith('1:'));
 const original=await scale.inputValue();
 const denominator=value=>Number(value.replace(/^1:/,'').replaceAll('.',''));
 await scale.fill(String(Math.round(denominator(original)/2)));await scale.press('Enter');
 assert.ok(Math.abs(denominator(await scale.inputValue())/denominator(original)-.5)<.02);
 await scale.fill(original);await scale.press('Enter');
 await active.locator('.studio-panel-shortcuts').getByRole('button',{name:'Bảng thuộc tính'}).click();
 await active.locator('.studio-attribute-host').waitFor();
 const measure=async()=>await active.evaluate(el=>{const box=el.getBoundingClientRect(),m=el.querySelector('.studio-dock-map').getBoundingClientRect();return {width:box.width,height:box.height,mapWidth:m.width,mapHeight:m.height,inside:m.left>=box.left-2&&m.right<=box.right+2&&m.top>=box.top-2&&m.bottom<=box.bottom+2,overflow:document.documentElement.scrollWidth>innerWidth}});
 for(const [width,height] of [[1440,900],[780,500],[1100,650],[1680,900],[860,550],[1280,800]]){await page.setViewportSize({width,height});await page.waitForTimeout(500);const r=await measure();assert.ok(r.inside&&!r.overflow&&r.mapWidth>=300&&r.mapHeight>=150,JSON.stringify({width,height,...r}));const menu=page.locator('.studio-menu');assert.equal(await menu.count(),1);await menu.locator('summary').first().click();const first=menu.locator('details[open] .studio-dropdown');await first.waitFor();const hit=await first.evaluate(el=>{const r=el.getBoundingClientRect();return !!document.elementFromPoint(r.left+8,r.top+8)?.closest('.studio-dropdown')});assert.equal(hit,true,'menu is clipped');await page.keyboard.press('Escape');assert.equal(await menu.locator('details[open]').count(),0);}
 const sash=active.locator('.dv-sash[role=separator][aria-orientation=vertical]').first();await sash.waitFor();const b=await sash.boundingBox();const before=(await map.boundingBox()).width;await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2-70,b.y+b.height/2,{steps:8});await page.mouse.up();await page.waitForTimeout(350);await page.waitForFunction(({before})=>Math.abs(document.querySelector('.studio-document-body:not([hidden]) .studio-dock-map').getBoundingClientRect().width-before)>10,{before},{timeout:4000});assert.ok((await measure()).inside);
 const canvas=active.locator('canvas.maplibregl-canvas');await page.getByRole('button',{name:'Snap',exact:true}).click();await page.getByLabel('Chế độ snapping').selectOption('vertex');await page.getByRole('button',{name:'Vẽ điểm',exact:true}).click();await page.waitForTimeout(700);const box=await canvas.boundingBox();await page.mouse.click(box.x+box.width/2+4,box.y+box.height/2+2);await page.getByRole('button',{name:'Ghi đối tượng',exact:true}).click();await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_edit'));const edit=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_edit').args.edit);assert.deepEqual(edit.xy,[106.7,11]);
 await page.getByRole('button',{name:'Vẽ đường',exact:true}).click();await page.mouse.click(box.x+box.width/2+20,box.y+box.height/2+20);page.once('dialog',d=>d.dismiss());await page.getByRole('button',{name:'Vẽ vùng',exact:true}).click();assert.equal(await page.getByRole('button',{name:'Vẽ đường',exact:true}).getAttribute('aria-pressed'),'true');await page.getByRole('button',{name:'Hủy bản nháp',exact:true}).click();console.log('PASS canonical snapping in actual Studio renderer and draft discard guard');
 await page.getByRole('button',{name:'＋ Dự án',exact:true}).click();await page.locator('.studio-recent button').nth(1).click();await page.waitForTimeout(600);assert.equal(await page.locator('.studio-document-body').count(),2);await page.evaluate(()=>{window.__calls.length=0;window.dispatchEvent(new CustomEvent('ovg:studio-command',{detail:{id:'edit.undo',projectId:'p2'}}))});await page.waitForTimeout(300);const history=await page.evaluate(()=>window.__calls.filter(x=>x.command==='desktop_history'));assert.deepEqual(history.map(x=>x.args.handle),['h-p2']);assert.deepEqual(errors,[]);
 await page.locator('.studio-menu summary').first().click();
 await page.locator('.studio-menu details[open]').getByText('Đóng dự án',{exact:true}).click();
 await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_close'&&c.args.handle==='h-p2'));
 assert.deepEqual(await page.evaluate(()=>window.__calls.filter(c=>c.command==='desktop_close').map(c=>c.args.handle)),['h-p2']);
 await page.waitForFunction(()=>document.querySelectorAll('.studio-document-body').length===1);
 await page.getByRole('button',{name:'Nhập lớp từ GPKG',exact:true}).click();
 const sourceLayer=page.getByRole('combobox',{name:/Lớp trong tệp/});
 assert.equal(await sourceLayer.inputValue(),'');
 assert.ok(await page.getByRole('button',{name:'Tạo lớp từ bảng',exact:true}).isDisabled());
 assert.ok(await sourceLayer.locator('option[value="elevation"]').isDisabled());
 await sourceLayer.selectOption('survey');
 assert.ok(await page.getByLabel('Giữ kiểu trường nguồn').isChecked());
 await page.getByRole('button',{name:'Tạo lớp từ bảng',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.ovg-layer-chip button[aria-pressed="true"]')?.textContent==='survey');
 const imported=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_create_layer').args);
 assert.deepEqual(imported,{handle:'h-p1',name:'survey',grant:'source',table:'survey',preserveSchema:true});
 await page.getByRole('button',{name:'Công cụ khác',exact:true}).click();
 await page.getByRole('button',{name:'Xuất lớp GeoPackage',exact:true}).click();
 await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_export'));
 assert.deepEqual(await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_export').args),{handle:'h-layer1',format:'gpkg_layer'});
 assert.deepEqual(errors,[]);
 console.log('PASS desktop application: six window sizes, menu visibility, pointer sash resize, two-project command isolation and close');
}finally{await browser.close();server.httpServer.close();server.httpServer.closeAllConnections?.();server.httpServer.unref();}
