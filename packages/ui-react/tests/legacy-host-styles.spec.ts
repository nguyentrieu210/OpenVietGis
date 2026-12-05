import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
const root=resolve(import.meta.dirname,'../../..');
const read=(path:string)=>readFileSync(resolve(root,path),'utf8');
async function styles(page:import('@playwright/test').Page){
 // Load the current application theme stack, not the retired SPEC077 palette.
 // addStyleTag(content) cannot follow a source-relative CSS @import.
 for(const path of [
  'packages/ui-react/node_modules/@arco-design/web-react/dist/css/arco.css',
  'packages/design-tokens/generated/arco-foundations.css',
  'packages/design-tokens/workbench.css',
  'apps/frontend/src/style.css',
  'packages/ui-react/src/preferences/styles.css',
  'packages/ui-react/src/styles.css',
  'packages/ui-react/src/workbench/styles/qgis-theme.css',
  'packages/ui-react/src/workbench/styles/ui-density.css',
  'apps/frontend/src/desktop/desktop.css'
 ])await page.addStyleTag({content:read(path)});
}
for(const theme of ['light','dark'] as const)test(`legacy hosts retain shared component ownership in ${theme}`,async({page})=>{
 await page.setViewportSize({width:390,height:640});
 await page.setContent(`<html data-ovg-theme="${theme}" data-ovg-density="touch"><body arco-theme="${theme}" class="ovg-arco-theme"><div class="ovg-arco-theme"><div class="qgis-studio"><div class="live-modal-body"><button id="legacy" class="primary">Legacy</button><button id="shared" class="arco-btn arco-btn-primary ovg-v2-button ovg-v2-button-primary">Shared</button><input id="shared-input" class="ovg-v2-input"/></div></div><div class="ovg-desktop"><div class="ovg-local-tools"><button id="desktop" class="arco-btn arco-btn-primary ovg-v2-button ovg-v2-button-primary">Desktop</button></div></div></div></body></html>`);
 await styles(page);
 // SPEC084 pinned Arco blue-6, independently asserted for both host types.
 const expected=theme==='dark'?'rgb(60, 126, 255)':'rgb(22, 93, 255)';
 for(const id of ['legacy','shared','desktop'])await expect(page.locator('#'+id)).toHaveCSS('background-color',expected);
 for(const id of ['shared','desktop','shared-input'])await expect(page.locator('#'+id)).toHaveCSS('min-height','48px');
 await expect(page.locator('#shared')).toHaveCSS('color',theme==='dark'?'rgb(23, 23, 26)':'rgb(255, 255, 255)');
 const alias=await page.locator('.qgis-studio').evaluate(el=>{const p=document.createElement('i');p.style.color='var(--ovg-primary)';el.appendChild(p);const value=getComputedStyle(p).color;p.remove();return value});
 expect(alias).toBe(expected);
 expect(await page.locator('.qgis-studio').evaluate(el=>getComputedStyle(el).getPropertyValue('--ovg-ui-inset').trim())).toBe('20px');
});
