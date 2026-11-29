// Verify the actual same-origin Keycloak form in the landing modal, without entering credentials.
import {chromium} from '@playwright/test';
import assert from 'node:assert/strict';
import {readFile,stat} from 'node:fs/promises';
import {resolve,extname} from 'node:path';
const origin=(process.env.OVG_AUTH_TEST_ORIGIN||'https://openvietgis.cloud').replace(/\/$/,'');
const root=process.env.OVG_CANDIDATE_DIST?resolve(process.env.OVG_CANDIDATE_DIST):null;
const types={'.html':'text/html','.js':'text/javascript','.css':'text/css','.webp':'image/webp','.png':'image/png','.svg':'image/svg+xml','.ico':'image/x-icon','.woff2':'font/woff2'};
const b=await chromium.launch({headless:true,args:['--no-sandbox','--disable-dev-shm-usage']});
try{for(const width of [390,1440]){
 const p=await b.newPage({viewport:{width,height:900},serviceWorkers:'block'});let popups=0;p.on('popup',()=>popups++);
 if(root)await p.route(origin+'/**',async r=>{const u=new URL(r.request().url());if(u.pathname.startsWith('/api/')||u.pathname.startsWith('/realms/')||u.pathname.startsWith('/resources/'))return r.continue();const f=resolve(root,'.'+(u.pathname==='/'?'/index.html':u.pathname));if(f.startsWith(root+'/')&&(await stat(f).catch(()=>null))?.isFile())return r.fulfill({contentType:types[extname(f)]||'application/octet-stream',body:await readFile(f)});return r.continue()});
 await p.goto(origin+'/');await p.locator('.pub-hero').waitFor();await p.evaluate(()=>{window.__ovgSpaMarker='keep-document'});if(width<1020)await p.locator('.pub-menu').click();await p.locator('#pub-navigation a[href="/features"]').click();await p.locator('h1').filter({hasText:'Năng lực nền tảng'}).waitFor();assert.equal(await p.evaluate(()=>window.__ovgSpaMarker),'keep-document');if(width<1020)await p.locator('.pub-menu').click();await p.locator('#pub-navigation a[href="/download"]').click();await p.locator('.pub-selects').waitFor();assert.equal(await p.evaluate(()=>window.__ovgSpaMarker),'keep-document');await p.goBack();await p.locator('h1').filter({hasText:'Năng lực nền tảng'}).waitFor();await p.goForward();await p.locator('.pub-selects').waitFor();assert.equal(await p.evaluate(()=>window.__ovgSpaMarker),'keep-document');await p.getByRole('button',{name:'Đăng nhập',exact:true}).click();
 const dialog=p.locator('dialog.landing-auth[open]'),frame=p.frameLocator('dialog.landing-auth iframe');
 await frame.locator('#username').waitFor({timeout:20000});await frame.locator('#password').waitFor();
 assert.equal(await frame.locator('html').evaluate(e=>e.classList.contains('ovg-embedded')),true);
 assert.equal(await frame.locator('#kc-header').isVisible(),false);
 assert.equal(await frame.locator('#social-google img').evaluate(e=>Math.round(e.getBoundingClientRect().width)),20);
 assert.equal(await frame.locator('#social-google').getAttribute('target'),'_top');
 assert.equal(popups,0);assert.equal(new URL(p.url()).pathname,'/download');assert.equal(await p.evaluate(()=>window.__ovgSpaMarker),'keep-document');
 await dialog.getByRole('button',{name:'Đóng',exact:true}).click();await dialog.waitFor({state:'hidden'});
 if(width<=1180 && !await p.locator(".pub-register").isVisible()) await p.locator(".pub-menu").click();
 await p.getByRole('button',{name:'Đăng ký',exact:true}).click();
 await frame.locator('#kc-register-form').waitFor({timeout:20000});
 assert.equal(popups,0);assert.equal(new URL(p.url()).pathname,'/download');assert.equal(await p.evaluate(()=>window.__ovgSpaMarker),'keep-document');
 await dialog.getByRole('button',{name:'Đóng',exact:true}).click();
 console.log('PASS embedded email login and registration, no popup',width);await p.close();
}}finally{await b.close()}
