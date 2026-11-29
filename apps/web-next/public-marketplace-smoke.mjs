import {chromium} from '@playwright/test';
import assert from 'node:assert/strict';
import {readFile,stat} from 'node:fs/promises';
import {resolve,extname} from 'node:path';
const origin=(process.env.OVG_AUTH_TEST_ORIGIN||'https://openvietgis.cloud').replace(/\/$/,'');
const root=process.env.OVG_CANDIDATE_DIST?resolve(process.env.OVG_CANDIDATE_DIST):null;
const types={'.html':'text/html','.js':'text/javascript','.css':'text/css','.webp':'image/webp','.png':'image/png','.svg':'image/svg+xml','.ico':'image/x-icon','.woff2':'font/woff2'};
const b=await chromium.launch({headless:true,args:['--no-sandbox','--disable-dev-shm-usage']});
try{for(const width of [390,1440]){
 const p=await b.newPage({viewport:{width,height:900},serviceWorkers:'block'}),errors=[];p.on('pageerror',e=>errors.push(e.message));
 let fixture=false;
 await p.route(origin+'/**',async r=>{const u=new URL(r.request().url());if(fixture&&u.pathname==='/api/v1/marketplace/catalog')return r.fulfill({json:{items:[{publisher_id:'fixture',publisher_name:'Fixture publisher',signature:'fixture-only',manifest:{extension_key:'partner_fixture',version:'1.0.0',display_name:'Fixture GIS',description:'Synthetic test only',capabilities:['map_view']}}]}});
 if(fixture&&u.pathname==='/api/v1/marketplace/v2/catalog')return r.fulfill({json:{items:[{envelope:{extension_key:'fixture_v2',publisher_id:'fixture',version:'2.0.0',host_api_range:'1.x',platforms:['web'],permissions:['read']},release_digest:'fixture-only',runtime_available:false}],profile:'metadata_only',web_read_only_enabled:false}});
 if(!root||u.pathname.startsWith('/api/')||u.pathname.startsWith('/realms/')||u.pathname.startsWith('/resources/'))return r.continue();
 const f=resolve(root,'.'+(u.pathname==='/'||u.pathname==='/plugins'?'/index.html':u.pathname));if(f.startsWith(root+'/')&&(await stat(f).catch(()=>null))?.isFile())return r.fulfill({contentType:types[extname(f)]||'application/octet-stream',body:await readFile(f)});return r.continue()});
 await p.goto(origin+'/');await p.locator('.pub-hero').waitFor();await p.evaluate(()=>window.__pluginSpa='same');
 if(width<1020)await p.locator('.pub-menu').click();await p.locator('#pub-navigation a[href="/plugins"]').click();await p.locator('.pub-plugin-toolbar').waitFor();await p.waitForFunction(()=>!document.querySelector('.pub-plugin-catalog > p[role=status]'));
 assert.equal(new URL(p.url()).pathname,'/plugins');assert.equal(await p.evaluate(()=>window.__pluginSpa),'same');assert.equal(await p.locator('.pub-header').count(),1);assert.equal(await p.locator('.pub-footer').count(),1);assert.equal(await p.locator('.marketplace-page').count(),0);assert.equal(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.equal(await p.locator('.pub-plugin-error').count(),0);
 await p.getByRole('heading',{name:'Quản lý và đánh số nhà',exact:true}).waitFor();await p.getByLabel('Loại plugin').selectOption('official');assert.equal(await p.locator('.pub-plugin-card').count(),1);await p.getByLabel('Tìm plugin').fill('số nhà');assert.equal(await p.locator('.pub-plugin-card').count(),1);await p.getByLabel('Tìm plugin').fill('');await p.getByLabel('Loại plugin').selectOption('all');
 await p.screenshot({path:'/tmp/ovg-plugins-'+width+'.jpg',type:'jpeg',quality:65});
 await p.getByRole('button',{name:'Đăng nhập',exact:true}).click();await p.frameLocator('dialog.landing-auth iframe').locator('#username').waitFor();await p.locator('dialog.landing-auth').getByRole('button',{name:'Đóng',exact:true}).click();assert.equal(await p.evaluate(()=>window.__pluginSpa),'same');
 await p.goBack();await p.locator('.pub-hero').waitFor();fixture=true;await p.goForward();await p.getByText('Fixture GIS',{exact:true}).waitFor();await p.getByRole('heading',{name:'fixture_v2',exact:true}).waitFor();
 await p.getByLabel('Tìm plugin').fill('Fixture GIS');assert.equal(await p.locator('.pub-plugin-card').count(),1);await p.getByLabel('Tìm plugin').fill('not found');await p.getByText('Không tìm thấy plugin',{exact:true}).waitFor();await p.getByRole('button',{name:'Xóa bộ lọc'}).click();await p.getByLabel('Loại plugin').selectOption('v2');assert.equal(await p.locator('.pub-plugin-card').count(),1);assert.equal(await p.locator('.pub-plugin-card').getByText('Chỉ xem metadata · runtime chưa bật').count(),1);
 await p.locator('.pub-lang').click();await p.getByLabel('Search plugins').waitFor();assert.equal(await p.evaluate(()=>window.__pluginSpa),'same');assert.deepEqual(errors,[]);
 await p.goto(origin+'/?marketplace=1');await p.locator('.pub-plugin-toolbar').waitFor();assert.equal(new URL(p.url()).pathname,'/plugins');
 console.log('PASS '+width+'px: live catalog, SPA/history, embedded auth, fixture filtering, v2 metadata, language, old URL');await p.close();
}}finally{await b.close()}
