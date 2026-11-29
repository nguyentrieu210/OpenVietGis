// Visual regression only; never submits credentials. Run against a permitted login endpoint.
import {chromium} from '@playwright/test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
const origin=(process.env.OVG_AUTH_TEST_ORIGIN||'https://openvietgis.cloud').replace(/\/$/,'');
const css=await readFile(new URL('../../infra/dev/keycloak/themes/openvietgis/login/resources/css/openvietgis-modal-v3.css',import.meta.url),'utf8');
const b=await chromium.launch({headless:true,args:['--no-sandbox','--disable-dev-shm-usage']});
try {
 for(const width of [320,390,520,1440]){
  const p=await b.newPage({viewport:{width,height:900}});
  if(!process.env.OVG_AUTH_VERIFY_DEPLOYED)await p.route('**/openvietgis-modal-v3.css',r=>r.fulfill({contentType:'text/css',body:css}));
  await p.route('**/vendor/patternfly-v5/*.css',r=>r.abort());
  await p.goto(origin+'/api/v1/auth/login/keycloak?prompt=login',{waitUntil:'domcontentloaded',timeout:20000});
  await p.locator('#social-google').waitFor();
  const m=await p.evaluate(()=>{
    const r=s=>{const e=document.querySelector(s),x=e.getBoundingClientRect();return {w:x.width,h:x.height,left:x.left,right:x.right,bottom:x.bottom}};
    return {user:r('#username'),password:r('#password'),submit:r('#kc-login'),google:r('#social-google img'),form:r('#kc-form-login'),scroll:document.documentElement.scrollWidth};
  });
  assert.ok(Math.abs(m.form.w-m.user.w)<=2,JSON.stringify(m));
  assert.ok(m.password.w>=m.user.w-60);
  assert.ok(m.google.w<=24&&m.google.h<=24);
  assert.ok(m.submit.h>=44&&Math.abs(m.submit.w-m.user.w)<=2);
  assert.ok(m.scroll<=width+1);
  console.log('PASS popup with missing vendor CSS',width,JSON.stringify(m));
  await p.close();
 }
}finally{await b.close()}
