import {chromium,expect} from '@playwright/test';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {preview} from 'vite';
const server=await preview({build:{outDir:resolve(process.env.OVG_STUDIO_DIST??'dist')},preview:{host:'127.0.0.1',port:0,strictPort:true}});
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
 case 'desktop_attribute_schema':return null;case 'desktop_attributes':return {generation:'0',rows:[],next:null};case 'desktop_viewport':return Array.from(new TextEncoder().encode(JSON.stringify({generation:'0',data:{type:'FeatureCollection',features:[{type:"Feature",id:"snap-fixture",geometry:{type:"Point",coordinates:[106.7,11]},properties:{}}]},truncated:false})));
 case 'desktop_photo_previews':return [];case 'desktop_photo_dataset':return null;case 'desktop_edit':return null;case 'desktop_history':return true;case 'desktop_generation':return '0';default:throw Error('Unexpected mock '+command);}}}}});
 // Exercise the same bundle as Web with the packaged Windows origin and fixture IPC.
 const assets='http://127.0.0.1:'+server.httpServer.address().port;
 await page.route('http://tauri.localhost/**',async route=>{
   const url=new URL(route.request().url());
   await route.fulfill({response:await route.fetch({url:assets+url.pathname+url.search})});
 });
 await page.goto('http://tauri.localhost/');await page.locator('.studio-recent button').first().waitFor();
 await page.keyboard.press('Control+k');
 await expect(page.getByRole('combobox',{name:'Tìm lệnh Workbench'})).toBeFocused();
 await page.keyboard.press('Escape');

 await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
 const homeInput=page.getByRole('textbox',{name:'Dòng lệnh GIS'});
 await homeInput.fill('ATTR');
 await homeInput.press('Enter');
 await page.getByText('ATTR · Không khả dụng trong trạng thái hiện tại.',{exact:true}).waitFor();
 assert.equal(await page.locator('.studio-attribute-host').count(),0);
 await page.locator('.studio-recent button').first().click();await page.locator('.studio-document-body:not([hidden]) .studio-project-frame').waitFor();await page.locator('.studio-document-body:not([hidden]) canvas.maplibregl-canvas').waitFor();
 const active=page.locator('.studio-document-body:not([hidden])');const map=active.locator('.studio-dock-map');
 assert.equal(await active.locator('.studio-attribute-host').count(),0);
 const scale=active.getByRole('combobox',{name:'Tỷ lệ bản đồ'});
 await page.waitForFunction(()=>document.querySelector('input[aria-label="Tỷ lệ bản đồ"]')?.value.startsWith('1:'));
 const original=await scale.inputValue();
 const denominator=value=>Number(value.replace(/^1:/,'').replaceAll('.',''));
 await scale.fill(String(Math.round(denominator(original)/2)));await scale.press('Enter');
 assert.ok(Math.abs(denominator(await scale.inputValue())/denominator(original)-.5)<.02);
 await scale.fill(original);await scale.press('Enter');
 const ribbon=page.getByTestId('gis-ribbon');
 await expect(ribbon.getByRole('button',{name:/Tìm công cụ/})).toHaveCount(0);
 await ribbon.getByRole('button',{name:'Lớp',exact:true}).click();
 const searchMenu=page.getByRole('region',{name:'Menu Lớp'});
 await expect(searchMenu.getByRole('button',{name:/Bảng thuộc tính/})).toBeVisible();
 await page.keyboard.press('Escape');
 await page.keyboard.press('Control+k');
 const search=page.getByRole('combobox',{name:'Tìm lệnh Workbench'});
 await expect(search).toBeFocused();
 await search.fill('bang thuoc tinh');
 await expect(page.getByRole('listbox',{name:'Kết quả tìm lệnh'}).getByRole('option',{name:/Bảng thuộc tính/}).first()).toBeVisible();
 await search.press('Escape');

 await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
 const commandLine=page.getByRole('textbox',{name:'Dòng lệnh GIS'});
 assert.ok(await commandLine.evaluate(el=>el===document.activeElement));
 await commandLine.fill('ATTR');
 await commandLine.press('Enter');
 await active.locator('.studio-attribute-host').waitFor();
 const measure=async()=>await active.evaluate(el=>{const box=el.getBoundingClientRect(),m=el.querySelector('.studio-dock-map').getBoundingClientRect();return {width:box.width,height:box.height,mapWidth:m.width,mapHeight:m.height,inside:m.left>=box.left-2&&m.right<=box.right+2&&m.top>=box.top-2&&m.bottom<=box.bottom+2,overflow:document.documentElement.scrollWidth>innerWidth}});
 for(const [width,height] of [[1440,900],[780,500],[1100,650],[1680,900],[860,550],[1280,800]]){await page.setViewportSize({width,height});await page.waitForTimeout(500);const r=await measure();assert.ok(r.inside&&!r.overflow&&r.mapWidth>=300&&r.mapHeight>=150,JSON.stringify({width,height,...r}));const menu=page.getByTestId('gis-ribbon');assert.equal(await menu.count(),1);const trigger=menu.getByRole('button',{name:'Dự án',exact:true});await trigger.click();const popup=page.getByRole('region',{name:'Menu Dự án',exact:true});await popup.waitFor();const hit=await popup.evaluate(el=>{const r=el.getBoundingClientRect();return el.contains(document.elementFromPoint(r.left+8,r.top+8))});assert.equal(hit,true,'menu is clipped');await page.keyboard.press('Escape');assert.equal(await popup.count(),0);assert.ok(await trigger.evaluate(el=>el===document.activeElement));}
 const sash=active.locator('.dv-sash[role=separator][aria-orientation=vertical]').first();await sash.waitFor();const b=await sash.boundingBox();const before=(await map.boundingBox()).width;await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2-70,b.y+b.height/2,{steps:8});await page.mouse.up();await page.waitForTimeout(350);await page.waitForFunction(({before})=>Math.abs(document.querySelector('.studio-document-body:not([hidden]) .studio-dock-map').getBoundingClientRect().width-before)>10,{before},{timeout:4000});assert.ok((await measure()).inside);
 const canvas=active.locator('canvas.maplibregl-canvas');await page.getByRole('button',{name:'Snap',exact:true}).click();await page.getByLabel('Chế độ snapping').selectOption('vertex');await page.getByRole('button',{name:'Vẽ điểm',exact:true}).click();await page.waitForTimeout(700);const box=await canvas.boundingBox();await page.mouse.click(box.x+box.width/2+4,box.y+box.height/2+2);await page.getByRole('button',{name:'Ghi đối tượng',exact:true}).click();await page.getByRole('dialog',{name:'Tạo đối tượng GIS'}).getByRole('button',{name:'Tạo đối tượng',exact:true}).click();await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_edit'));const edit=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_edit').args.edit);assert.deepEqual(edit.xy,[106.7,11]);
 await page.getByRole('button',{name:'Vẽ đường',exact:true}).click();await page.mouse.click(box.x+box.width/2+20,box.y+box.height/2+20);page.once('dialog',d=>d.dismiss());await page.getByRole('button',{name:'Vẽ vùng',exact:true}).click();assert.equal(await page.getByRole('button',{name:'Vẽ đường',exact:true}).getAttribute('aria-pressed'),'true');console.log('PASS canonical snapping in actual Studio renderer');
 const openPicker=async()=>{
   await page.getByTestId('gis-ribbon').getByRole('button',{name:'Dự án',exact:true}).click();
   await page.getByRole('region',{name:'Menu Dự án'}).getByText('Mở dự án',{exact:true}).click();
   return page.getByRole('dialog',{name:'Mở dự án'});
 };
 let picker=await openPicker();
 await picker.getByRole('textbox',{name:'Tìm dự án'}).fill('p2');
 await picker.getByRole('button',{name:/p2/}).waitFor();
 assert.equal(await picker.getByRole('button',{name:/p1/}).count(),0);
 await page.keyboard.press('Escape');
 await picker.waitFor({state:'detached'});
 assert.equal(await page.locator('.studio-document-body').count(),1);
 assert.deepEqual(await page.evaluate(()=>window.__calls.filter(c=>c.command==='desktop_open').map(c=>c.args.id)),['p1']);
 picker=await openPicker();
 await picker.getByRole('button',{name:/p2/}).click();
 const pending=page.getByRole('dialog',{name:'Thay đổi chưa lưu'});
 await pending.getByRole('button',{name:'Hủy',exact:true}).click();
 assert.equal(await page.locator('.studio-document-body').count(),1);
 assert.equal(await page.getByRole('button',{name:'Vẽ đường',exact:true}).getAttribute('aria-pressed'),'true');
 picker=await openPicker();
 await picker.getByRole('button',{name:/p2/}).click();
 await pending.getByRole('button',{name:'Bỏ thay đổi'}).click();
 await page.waitForTimeout(600);assert.equal(await page.locator('.studio-document-body').count(),2);await page.evaluate(()=>{window.__calls.length=0;window.dispatchEvent(new CustomEvent('ovg:studio-command',{detail:{id:'edit.undo',projectId:'p2'}}))});await page.waitForTimeout(300);const history=await page.evaluate(()=>window.__calls.filter(x=>x.command==='desktop_history'));assert.deepEqual(history.map(x=>x.args.handle),['h-p2']);assert.deepEqual(errors,[]);
 await page.getByTestId('gis-ribbon').getByRole('button',{name:'Dự án',exact:true}).click();
 await page.getByRole('region',{name:'Menu Dự án',exact:true}).getByText('Đóng dự án',{exact:true}).click();
 await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_close'&&c.args.handle==='h-p2'));
 assert.deepEqual(await page.evaluate(()=>window.__calls.filter(c=>c.command==='desktop_close').map(c=>c.args.handle)),['h-p2']);
 await page.waitForFunction(()=>document.querySelectorAll('.studio-document-body').length===1);
 await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).fill('LAYERS');
 await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).press('Enter');
 await page.getByRole('button',{name:'Nhập lớp từ GPKG',exact:true}).click();
 const sourceLayer=page.getByRole('combobox',{name:/Lớp trong tệp/});
 assert.equal(await sourceLayer.inputValue(),'');
 assert.ok(await page.getByRole('button',{name:'Tạo lớp từ bảng',exact:true}).isDisabled());
 assert.ok(await sourceLayer.locator('option[value="elevation"]').isDisabled());
 await sourceLayer.selectOption('survey');
 assert.ok(await page.getByLabel('Giữ kiểu trường nguồn').isChecked());
 await page.getByRole('button',{name:'Tạo lớp từ bảng',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.ovg-local-layer-tree .qgis-layer-name[aria-pressed="true"]')?.textContent==='survey');
 const imported=await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_create_layer').args);
 assert.deepEqual(imported,{handle:'h-p1',name:'survey',grant:'source',table:'survey',preserveSchema:true});
 await page.getByRole('button',{name:'Công cụ khác',exact:true}).click();
 await page.getByRole('button',{name:'Xuất lớp GeoPackage',exact:true}).click();
 await page.waitForFunction(()=>window.__calls.some(c=>c.command==='desktop_export'));
 assert.deepEqual(await page.evaluate(()=>window.__calls.find(c=>c.command==='desktop_export').args),{handle:'h-layer1',format:'gpkg_layer'});
 assert.deepEqual(errors,[]);
 console.log('PASS desktop application: six window sizes, menu visibility, pointer sash resize, two-project command isolation and close');
 await page.reload();
 await page.evaluate(()=>{
   const original=window.__TAURI__.core.invoke;
   const ids=['a0000000-0000-0000-0000-000000000001','b0000000-0000-0000-0000-000000000002'];
   const leases=new Set();
   window.__switchFixture={ids,leases,denyClose:true};
   window.__TAURI__.core.invoke=async(command,args)=>{
     switch(command){
       case 'unified_list':return ids.map(id=>({id}));
       case 'unified_open':
         if(leases.has(args.id))throw Error('RESOURCE_LIMIT');
         leases.add(args.id);return {id:args.id,handle:args.id};
       case 'unified_catalog':return {revision:'0',layers:[],relations:[]};
       case 'unified_asset_list':return [];
       case 'unified_close':
         if(args.handle===ids[0]&&window.__switchFixture.denyClose)throw Error('CAD_EDITOR_ACTIVE');
         leases.delete(args.handle);return;
       default:return original(command,args);
     }
   };
 });
 await page.getByRole('navigation',{name:'Phân hệ nghiệp vụ'}).getByRole('button',{name:'CAD',exact:true}).click();
 const sqlitePicker=page.getByRole('dialog',{name:'Mở dự án'});
 const projectSearch=sqlitePicker.getByRole('textbox',{name:'Tìm dự án'});
 const ids=await page.evaluate(()=>window.__switchFixture.ids);
 async function browse(){
   await page.locator('.ovg-workbench-search-button').click();
   const palette=page.getByRole('combobox',{name:'Tìm lệnh Workbench'});
   await expect(palette).toBeFocused();
   await palette.fill('OPEN');await palette.press('Enter');
   await expect(projectSearch).toBeFocused();
 }
 async function selectProject(id){
   await projectSearch.fill(id);
   await expect(sqlitePicker.locator('.ovg-ws-card')).toHaveCount(1);
   await projectSearch.press('Enter');
 }
 const answerConfirm=name=>page.getByRole('dialog',{name:'Xác nhận',exact:true}).getByRole('button',{name,exact:true}).click();
 await browse();await selectProject(ids[0]);
 await expect(sqlitePicker).toHaveCount(0);
 async function openBatch(){
   await page.locator('.dv-tab').filter({hasText:'Dữ liệu và tài nguyên'}).click();
   const section=page.getByTestId('unified-dock-data').locator('details').filter({has:page.getByText('Giao dịch nhiều lớp',{exact:true})});
   if(await section.getAttribute('open')===null)await section.locator('summary').click();
   return section.getByRole('textbox',{name:'Batch edits links'});
 }
 const draft='{ "edits": [], "links": [] }';
 const batch=await openBatch();await batch.fill(draft);
 await browse();await projectSearch.press('Escape');await expect(batch).toHaveValue(draft);
 await browse();await selectProject(ids[1]);await answerConfirm('Hủy');
 await expect(sqlitePicker).toBeVisible();
 await selectProject(ids[1]);await answerConfirm('Đồng ý');
 await expect(sqlitePicker.getByRole('alert')).toContainText('CAD_EDITOR_ACTIVE');
 assert.deepEqual(await page.evaluate(()=>[...window.__switchFixture.leases]),[ids[0]]);
 await projectSearch.press('Escape');await expect(batch).toHaveValue(draft);
 await page.evaluate(()=>{window.__switchFixture.denyClose=false});
 await browse();await selectProject(ids[1]);await answerConfirm('Đồng ý');
 await expect(sqlitePicker).toHaveCount(0);
 await expect(await openBatch()).toHaveValue('{"edits":[],"links":[]}');
 assert.deepEqual(await page.evaluate(()=>[...window.__switchFixture.leases]),[ids[1]]);
 assert.deepEqual(errors,[]);
 console.log('PASS SQLite picker in Studio Chromium: keyboard OPEN, full ID, canceled switch, CAD close veto, draft isolation and handle cleanup');
}finally{await browser.close();server.httpServer.close();server.httpServer.closeAllConnections?.();server.httpServer.unref();}
