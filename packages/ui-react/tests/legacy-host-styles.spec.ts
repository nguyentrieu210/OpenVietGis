import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
const root=resolve(import.meta.dirname,'../../..');
const read=(path:string)=>readFileSync(resolve(root,path),'utf8');
async function styles(page:import('@playwright/test').Page){
 for(const path of ['apps/web-next/src/style.css','packages/design-tokens/generated/tokens.css','packages/ui-react/src/preferences/styles.css','packages/ui-react/src/styles.css','apps/web-next/src/qgis-theme.css','apps/web-next/src/ui-density.css','apps/web-next/src/desktop/desktop.css'])await page.addStyleTag({content:read(path)});
}
for(const theme of ['light','dark'] as const)test(`legacy hosts retain shared component ownership in ${theme}`,async({page})=>{
 await page.setViewportSize({width:390,height:640});
 await page.setContent(`<html data-ovg-theme="${theme}" data-ovg-density="touch"><body><div class="qgis-studio"><div class="live-modal-body"><button id="legacy" class="primary">Legacy</button><button id="shared" class="ovg-v2-button ovg-v2-button-primary">Shared</button><input id="shared-input" class="ovg-v2-input"/></div></div><div class="ovg-desktop"><div class="ovg-local-tools"><button id="desktop" class="ovg-v2-button ovg-v2-button-primary">Desktop</button></div></div></body></html>`);
 await styles(page);
 const expected=theme==='dark'?'rgb(98, 169, 229)':'rgb(21, 101, 169)';
 for(const id of ['legacy','shared','desktop'])await expect(page.locator('#'+id)).toHaveCSS('background-color',expected);
 for(const id of ['shared','desktop','shared-input'])await expect(page.locator('#'+id)).toHaveCSS('min-height','48px');
 await expect(page.locator('#shared')).toHaveCSS('color',theme==='dark'?'rgb(16, 32, 44)':'rgb(255, 255, 255)');
 expect(await page.locator('.qgis-studio').evaluate(el=>getComputedStyle(el).getPropertyValue('--ovg-primary').trim())).toBe(theme==='dark'?'#62a9e5':'#1565a9');
 expect(await page.evaluate(()=>getComputedStyle(document.documentElement).getPropertyValue('--ovg-ui-inset').trim())).toBe('20px');
});
