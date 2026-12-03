import {test,expect} from '@playwright/test';
import {normalizeShortcut,CommandRegistry} from '../src/commands';
import {searchCommands,resolveCommand} from '../src/commands/discovery';
import {cleanPreferences} from '../src/preferences';
import {validatePresentation,type UniversalSession} from '../src/plugin';
test('command conflicts, dynamic permissions, preferences and plugin schema guard',async()=>{
 const r=new CommandRegistry(),c={scope:'p',locale:'en' as const,capabilities:new Set<string>()};let count=0;
 const cmd={id:'map.zoom',labels:{en:'Zoom',vi:'Zoom'},group:'map',shortcut:'Ctrl+Shift+Z',capability:'map.read',run:()=>{count++}};
 r.register(cmd);expect(normalizeShortcut('shift+ctrl+z')).toBe('ctrl+shift+z');expect(()=>r.register({...cmd,id:'map.other'})).toThrow();await expect(r.execute(cmd.id,()=>c)).rejects.toThrow();c.capabilities.add('map.read');await r.execute(cmd.id,()=>c);expect(count).toBe(1);
 const scoped={id:'layer.edit',labels:{en:'Edit',vi:'Sửa'},group:'layer',platforms:['web','desktop'] as const,documentTypes:['gis'],permission:'feature.write',run:()=>{count++}};
 r.register(scoped);const denied={...c,platform:'mobile' as const,documentType:'gis',permissions:new Set(['feature.write'])};expect(r.reason(scoped.id,denied)).toBe('unsupported-platform');
 const allowed={...denied,platform:'desktop' as const};expect(r.reason(scoped.id,allowed)).toBeNull();await r.execute(scoped.id,()=>allowed);expect(count).toBe(2);
 const shortcut={id:'command.palette',labels:{en:'Command palette',vi:'Tìm lệnh'},group:'view',shortcut:'ctrl+k',run:()=>{count++}};r.register(shortcut);
 let prevented=false;const meta={key:'k',metaKey:true,ctrlKey:false,altKey:false,shiftKey:false,isComposing:false,repeat:false,defaultPrevented:false,target:null,preventDefault:()=>{prevented=true}} as unknown as KeyboardEvent;expect(await r.keyboard(meta,()=>c)).toBe(true);expect(prevented).toBe(true);expect(count).toBe(3);
 const legacy=[{alias:'UNDO',semanticId:'edit.undo',label:'Hoàn tác',group:'Biên tập',run:()=>{}}];expect(resolveCommand(legacy,'edit.undo',{} as Record<string,string>)?.alias).toBe('UNDO');expect(searchCommands(legacy,'edit.undo',{} as Record<string,string>)[0]?.alias).toBe('UNDO');
 expect(cleanPreferences({theme:'invalid',locale:'en'}).theme).toBe('system');
 const s:UniversalSession={scopeId:'p',sessionId:'s1',nodes:[{id:'a',kind:'button',label:'x',binding:'bad',children:[]}],actions:new Set(),fields:new Set(),invoke:async()=>{},isCurrent:()=>true};expect(validatePresentation(s)).toBe(false);
});
test('100k virtual grid, cell edit, selection, filter',async({page})=>{
 await page.goto('/?platform');await expect(page.getByText('100000 rows · 0 selected')).toBeVisible();
 await expect.poll(()=>page.locator('[data-grid-row]').count()).toBeLessThan(60);
 await page.getByRole('checkbox',{name:'Select row-0',exact:true}).check();await expect(page.getByText('100000 rows · 1 selected')).toBeVisible();
 await page.getByRole('button',{name:'Feature 0',exact:true}).click();await page.getByLabel('Edit value').fill('Changed');await page.getByRole('button',{name:'Save cell'}).click();await expect(page.getByTestId('platform-status')).toContainText('"revision":"r1"');
 await page.locator('.ovg-grid-scroll').evaluate(el=>el.scrollTop=el.scrollHeight);await expect.poll(()=>page.locator('[data-grid-row]').count()).toBeLessThan(60);await expect(page.getByRole('button',{name:'Feature 99999',exact:true})).toBeVisible();
 await page.getByLabel('Filter attributes').fill('Feature 99999');await expect(page.getByText('1 rows · 1 selected')).toBeVisible();
});
test('plugin host callback, command palette and theme preferences',async({page})=>{
 await page.goto('/?platform');await page.getByLabel('Notice').fill('hello');await page.getByRole('button',{name:'Send notice'}).click();await expect(page.getByRole('region',{name:'Read-only plugin'})).toContainText('hello');
 await page.getByRole('button',{name:'Command palette'}).click();await page.getByRole('option',{name:/Zoom map/}).click();await expect(page.getByTestId('platform-status')).toHaveText('zoom');
 await page.getByLabel('Theme',{exact:true}).selectOption('dark');await expect(page.locator('html')).toHaveAttribute('data-ovg-theme','dark');await page.getByLabel('Contrast').selectOption('high');await expect(page.locator('html')).toHaveAttribute('data-ovg-contrast','high');
});
test('revoked plugin session discards private input and output before restoration',async({page})=>{
 await page.goto('/?platform');await page.getByLabel('Notice').fill('private draft');await page.getByRole('button',{name:'Send notice'}).click();await expect(page.getByRole('region',{name:'Read-only plugin'})).toContainText('private draft');
 await page.getByRole('button',{name:'Revoke plugin'}).click();await expect(page.getByRole('alert')).toHaveText('Plugin unavailable');await expect(page.getByLabel('Notice')).toHaveCount(0);await expect(page.getByText('private draft')).toHaveCount(0);
 await page.getByRole('button',{name:'Restore plugin'}).click();await expect(page.getByLabel('Notice')).toHaveValue('');await expect(page.getByRole('region',{name:'Read-only plugin'})).not.toContainText('private draft');
});
