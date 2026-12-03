import {chromium} from "@playwright/test";
import assert from 'node:assert/strict';
if(!process.env.OVG_LAB_URL)throw Error("Set OVG_LAB_URL to the Rauthy-enabled DEV origin");
const browser=await chromium.launch({headless:true,args:['--no-sandbox','--disable-dev-shm-usage']});
const origin=new URL(process.env.OVG_LAB_URL).origin;
try{
 const context=await browser.newContext({viewport:{width:1280,height:800},locale:'vi-VN'});
 const page=await context.newPage();
 let popupCount=0;
 page.on('popup',()=>popupCount++);
 let fatal=[];
 page.on('pageerror',err=>fatal.push(String(err).slice(0,240)));
 await page.goto(origin+'/login?return_to=%2Fapp',{waitUntil:'domcontentloaded',timeout:25000});
 const dialog=page.getByRole('dialog');
 await dialog.waitFor({state:'visible',timeout:25000});
 const primary=dialog.getByRole('button',{name:/Tiếp tục với OpenVietGIS|Continue with OpenVietGIS/});
 await primary.waitFor({state:'visible',timeout:20000});
 assert.equal(await primary.isEnabled(),true);
 assert.equal(await dialog.locator('input[type=password]').count(),0);
 assert.equal(await dialog.locator('details[open]').count(),0);
 console.log('Desktop modal: PASS; primary provider; legacy options collapsed.');
 if(await dialog.locator('details summary').count()){
  await dialog.locator('details summary').click();
  assert.equal(await dialog.locator('details[open]').count(),1);
  await dialog.locator('details summary').click();
  console.log('Legacy account recovery disclosure: PASS');
 }
 await primary.waitFor({state:'visible'});
 await page.waitForTimeout(800);
 await Promise.all([page.waitForURL(u=>u.pathname.startsWith('/auth/v1/oidc/authorize'),{timeout:30000,waitUntil:'domcontentloaded'}),primary.click()]);
 const u=new URL(page.url());
 assert.equal(u.origin,origin);
 assert.equal(u.searchParams.get('client_id'),'openvietgis');
 assert.equal(u.searchParams.get('code_challenge_method'),'S256');
 assert.equal(u.searchParams.get('redirect_uri'),origin+'/api/v1/auth/callback/rauthy');
 assert.equal(popupCount,0);
 assert.equal(context.pages().length,1);
 console.log('Real OIDC redirect: PASS; same tab, PKCE S256, no popup');
 await page.goto(origin+'/register',{waitUntil:'domcontentloaded',timeout:25000});
 const available=await page.request.get(origin+'/api/v1/auth/providers');
 assert.equal(available.ok(),true);
 const providers=await available.json();
 if(providers.every(p=>p.existing_accounts_only)){
  await page.getByRole('dialog').getByText(/Tạm thời chưa mở đăng ký|Registration is temporarily unavailable/).waitFor({timeout:20000});
  console.log('Registration disabled during migration: PASS');
 }else{
  await page.getByRole('dialog').getByRole('button',{name:/Tạo tài khoản|Create account/}).waitFor({timeout:20000});
  console.log('Registration entry follows available providers: PASS');
 }
 assert.equal(popupCount,0);
 const mobile=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,deviceScaleFactor:1,locale:'vi-VN'});
 const mp=await mobile.newPage();
 await mp.goto(origin+'/login',{waitUntil:'domcontentloaded',timeout:25000});
 const md=mp.getByRole('dialog');
 await md.getByRole('button',{name:/Tiếp tục với OpenVietGIS|Continue with OpenVietGIS/}).waitFor({timeout:20000});
 const bounds=await md.boundingBox();
 assert(bounds && bounds.x>=-1 && bounds.x+bounds.width<=391);
 console.log('390px mobile modal fits viewport: PASS');
 console.log('Page errors observed:',fatal.length);
 assert.equal(fatal.length,0,fatal.join('\n'));
 await context.close();await mobile.close();
}finally{await browser.close()}
