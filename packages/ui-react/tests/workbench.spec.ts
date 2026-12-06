import {test,expect} from '@playwright/test';

test('restoring a layout created before an inspector opened retains its draft',async({page})=>{
 await page.goto('/?workbench&captureLayout');
 const map=page.getByTestId('map-panel');
 const mount=await map.getAttribute('data-mount');
 await page.getByRole('button',{name:'Close Inspector'}).click();
 await page.getByRole('button',{name:'Capture layout'}).click();
 await page.getByLabel('Panel',{exact:true}).selectOption('inspector');
 await page.getByRole('button',{name:'Open panel'}).click();
 const draft=page.getByRole('textbox',{name:'Inspector draft'});
 await draft.fill('pending edit');
 await page.getByRole('button',{name:'Restore captured layout'}).click();
 await page.getByRole('button',{name:'Open panel'}).click();
 await expect(draft).toHaveValue('pending edit');
 await expect(map).toHaveAttribute('data-mount',mount!);
});

test('a failed inspector can retry without remounting the edited map',async({page})=>{
 await page.goto('/?workbench');
 const map=page.getByTestId('map-panel');
 const mount=await map.getAttribute('data-mount');
 await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByRole('button',{name:'Fail inspector'}).click();
 const failure=page.getByRole('alert').filter({hasText:'Unable to display panel'});
 await expect(failure).toContainText('Inspector');
 await failure.getByRole('button',{name:'Retry'}).click();
 await expect(page.getByRole('button',{name:'Fail inspector'})).toBeVisible();
 await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
});
const layoutKey=(s:{account:string;organization?:string;project:string;workspace:string;device?:string})=>'ovg:workbench:v2:'+JSON.stringify([s.account,s.organization??'',s.project,s.workspace,s.device??'']);
const legacyLayoutKey=(s:{account:string;project:string;workspace:string})=>'ovg:workbench:v1:'+JSON.stringify([s.account,s.project,s.workspace]);
test('tab split float and restore retain canvas state while moving panels',async({page})=>{
 await page.goto('/?workbench');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');
 await page.getByRole('button',{name:'Dock tab',exact:true}).click();
 await page.getByLabel('Panel',{exact:true}).selectOption('map');await page.getByRole('button',{name:'Open panel'}).click();
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();await expect(map).toHaveAttribute('data-mount',mount!);
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');await page.getByRole('button',{name:'Dock right'}).click();
 await page.getByRole('button',{name:'Float panel'}).click();await expect(page.getByTestId('layers-panel')).toBeVisible();
 await page.getByRole('button',{name:'Dock left'}).click();await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(page.getByTestId('saved')).toHaveText('saved');
 await page.waitForTimeout(250);
 const key=layoutKey({account:'a',project:'p1',workspace:'gis'});
 const before=await page.evaluate(k=>localStorage.getItem(k),key);expect(before).toBeTruthy();
 await page.reload();await expect(page.getByTestId('layers-panel')).toBeVisible();await expect(page.getByTestId('saved')).toHaveText('saved');
});
test('close and reopen, account scope and corrupt layout fallback',async({page})=>{
 await page.goto('/?workbench');await expect(page.getByTestId('map-panel')).toBeVisible();
 await page.getByRole('button',{name:'Close Inspector'}).click();await expect(page.getByTestId('inspector-panel')).toHaveCount(0);
 await page.getByLabel('Panel',{exact:true}).selectOption('attributes');await page.getByRole('button',{name:'Open panel'}).click();
 await expect(page.getByTestId('attributes-panel')).toBeVisible();await page.waitForTimeout(250);
 await page.getByRole('button',{name:'Switch account'}).click();await expect(page.getByTestId('inspector-panel')).toBeVisible();await expect(page.getByTestId('attributes-panel')).toHaveCount(0);
 await page.getByRole('button',{name:'Switch account'}).click();await expect(page.getByTestId('attributes-panel')).toBeVisible();
 await page.evaluate(k=>localStorage.setItem(k,'{"version":999}'),layoutKey({account:'a',project:'p1',workspace:'gis'}));await page.reload();await expect(page.getByTestId('inspector-panel')).toBeVisible();
});
test('floating roundtrip, invalid component and popout rejected',async({page})=>{
 await page.goto('/?workbench');await expect(page.getByTestId('map-panel')).toBeVisible();
 const k=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');await page.getByRole('button',{name:'Float panel'}).click();
 await expect.poll(async()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)||'{}').layout?.floatingGroups?.length||0,k)).toBe(1);
 await page.reload();await expect(page.getByTestId('layers-panel')).toBeVisible();
 await expect.poll(async()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)||'{}').layout?.floatingGroups?.length||0,k)).toBe(1);
 await page.evaluate(key=>{const x=JSON.parse(localStorage.getItem(key)!);x.layout.panels.layers.contentComponent='untrusted';localStorage.setItem(key,JSON.stringify(x))},k);
 await page.reload();await expect(page.getByTestId('layers-panel')).toBeVisible();
 await expect.poll(async()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)||'{}').layout?.panels?.layers?.contentComponent,k)).toBe('layers');
 await page.evaluate(key=>{const x=JSON.parse(localStorage.getItem(key)!);x.layout.popoutGroups=[{url:'https://example.invalid'}];localStorage.setItem(key,JSON.stringify(x))},k);
 await page.reload();await expect(page.getByTestId('map-panel')).toBeVisible();
 await expect.poll(async()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)||'{}').layout?.popoutGroups?.length||0,k)).toBe(0);
});
test('splitter resize preserves canvas and reset recovers defaults',async({page})=>{
 await page.goto('/?workbench');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();const mount=await map.getAttribute('data-mount');
 const sash=page.locator('.dv-sash').first();await expect(sash).toBeVisible();const b=await sash.boundingBox();const before=(await map.boundingBox())!.width;
 await page.mouse.move(b!.x+b!.width/2,b!.y+b!.height/2);await page.mouse.down();await page.mouse.move(b!.x+b!.width/2+80,b!.y+b!.height/2,{steps:8});await page.mouse.up();
 await expect.poll(async()=>Math.abs((await map.boundingBox())!.width-before)).toBeGreaterThan(10);
 await expect(map).toHaveAttribute('data-mount',mount!);
 await page.getByRole('button',{name:'Close Inspector'}).click();await page.getByRole('button',{name:'Reset layout'}).click();await expect(page.getByTestId('inspector-panel')).toBeVisible();await expect(map).toHaveAttribute('data-mount',mount!);
});
test('dynamic registry adds and revokes a plugin without remounting the map, even when locked',async({page})=>{
 await page.goto('/?workbench');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByRole('button',{name:'Toggle plugin'}).click();
 await page.getByLabel('Panel',{exact:true}).selectOption('plugin:survey:results');
 await page.getByRole('button',{name:'Open panel'}).click();
 await expect(page.getByTestId('plugin:survey:results-panel')).toBeVisible();
 await page.getByRole('button',{name:'Toggle lock'}).click();
 await page.getByRole('button',{name:'Toggle plugin'}).click();
 await expect(page.getByTestId('plugin:survey:results-panel')).toHaveCount(0);
 await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
 const k=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await expect.poll(async()=>page.evaluate(key=>Object.keys(JSON.parse(localStorage.getItem(key)||'{}').layout?.panels||{}).includes('plugin:survey:results'),k)).toBe(false);
});

test('layout persistence works without an onPersistence observer',async({page})=>{
 await page.goto('/?workbench&noPersistenceCallback');await expect(page.getByTestId('map-panel')).toBeVisible();
 await page.getByLabel('Panel',{exact:true}).selectOption('attributes');
 await page.getByRole('button',{name:'Open panel'}).click();
 const k=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await expect.poll(async()=>page.evaluate(key=>Boolean(JSON.parse(localStorage.getItem(key)||'{}').layout?.panels?.attributes),k)).toBe(true);
 await page.reload();await expect(page.getByTestId('attributes-panel')).toBeVisible();
});
test('existing tab close controls follow live lock state',async({page})=>{
 await page.goto('/?workbench');const close=page.getByRole('button',{name:'Close Inspector'});
 await expect(close).toBeEnabled();await page.getByRole('button',{name:'Toggle lock'}).click();
 await expect(close).toBeDisabled();await page.getByRole('button',{name:'Toggle lock'}).click();await expect(close).toBeEnabled();
});

test('hide and reveal a tool group without disposing map or tool content',async({page})=>{
 await page.goto('/?workbench');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');
 await page.getByRole('button',{name:'Hide group',exact:true}).click();
 await expect(page.getByTestId('layers-panel')).not.toBeVisible();
 await page.getByRole('button',{name:'Show hidden groups',exact:true}).click();
 await expect(page.getByTestId('layers-panel')).toBeVisible();
 await expect(map).toHaveAttribute('data-mount',mount!);
});

test('switch workspace without page navigation and preserve each scoped layout',async({page})=>{
 await page.goto('/?workbench');await expect(page.getByTestId('map-panel')).toBeVisible();
 await page.evaluate(()=>{(window as any).__workspaceNavigationSentinel='retained'});
 await page.getByLabel('Panel',{exact:true}).selectOption('attributes');await page.getByRole('button',{name:'Open panel'}).click();
 await expect(page.getByTestId('attributes-panel')).toBeVisible();
 await expect.poll(async()=>page.evaluate(k=>Boolean(JSON.parse(localStorage.getItem(k)||'{}').layout?.panels?.attributes),layoutKey({account:'a',project:'p1',workspace:'gis'}))).toBe(true);
 await page.getByRole('button',{name:'Switch workspace'}).click();await expect(page.getByTestId('map-panel')).toBeVisible();await expect(page.getByTestId('attributes-panel')).toHaveCount(0);
 await page.getByRole('button',{name:'Switch workspace'}).click();await expect(page.getByTestId('attributes-panel')).toBeVisible();expect(await page.evaluate(()=>(window as any).__workspaceNavigationSentinel)).toBe('retained');
});
test('revoking a hidden plugin group resumes layout persistence',async({page})=>{
 await page.goto('/?workbench');await expect(page.getByTestId('map-panel')).toBeVisible();
 await page.getByRole('button',{name:'Toggle plugin'}).click();await page.getByLabel('Panel',{exact:true}).selectOption('plugin:survey:results');await page.getByRole('button',{name:'Open panel'}).click();
 await page.getByRole('button',{name:'Hide group',exact:true}).click();await expect(page.getByRole('button',{name:'Show hidden groups'})).toBeVisible();
 await page.getByRole('button',{name:'Toggle plugin'}).click();await expect(page.getByRole('button',{name:'Show hidden groups'})).toHaveCount(0);
 await page.getByLabel('Panel',{exact:true}).selectOption('attributes');await page.getByRole('button',{name:'Open panel'}).click();
 await expect.poll(async()=>page.evaluate(k=>Boolean(JSON.parse(localStorage.getItem(k)||'{}').layout?.panels?.attributes),layoutKey({account:'a',project:'p1',workspace:'gis'}))).toBe(true);
});


test('studio preset starts map-first and preserves user resize after release',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench&studioPreset');
 const map=page.getByTestId('map-panel');await expect(map).toBeVisible();const mount=await map.getAttribute('data-mount');
 const body=page.locator('.ovg-workbench-body');
 const ratio=async()=>{const m=await map.boundingBox(),b=await body.boundingBox();return m!.width/b!.width};
 expect(await ratio()).toBeGreaterThanOrEqual(.65);
 const sashes=page.locator('.dv-sash');const n=await sashes.count();let target:{x:number;y:number;width:number;height:number}|null=null;
 for(let i=0;i<n;i++){const b=await sashes.nth(i).boundingBox();if(b&&b.height>200&&b.width<20){target=b;break}}
 expect(target).not.toBeNull();
 await page.mouse.move(target!.x+target!.width/2,target!.y+target!.height/2);await page.mouse.down();await page.mouse.move(900,target!.y+target!.height/2,{steps:12});await page.mouse.up();
 await page.waitForTimeout(500);expect((await map.boundingBox())!.width).toBeGreaterThanOrEqual(359);expect(await ratio()).toBeLessThan(.65);await expect(map).toHaveAttribute('data-mount',mount!);
});


test('sub-minimum viewport normalizes tool docks without horizontal page overflow',async({page})=>{
 await page.setViewportSize({width:700,height:480});await page.goto('/?workbench');
 const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 await expect.poll(async()=>Math.round((await map.boundingBox())!.width)).toBeGreaterThanOrEqual(360);
 await expect.poll(async()=>Math.round((await map.boundingBox())!.height)).toBeGreaterThanOrEqual(240);
 const overflow=await page.evaluate(()=>document.documentElement.scrollWidth-document.documentElement.clientWidth);expect(overflow).toBeLessThanOrEqual(1);
});


test('splitters expose separator semantics and keyboard resize through Dockview',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench');const map=page.getByTestId('map-panel');
 const mount=await map.getAttribute('data-mount');const sash=page.locator('.dv-sash[role="separator"]').first();await expect(sash).toBeVisible();
 await expect(sash).toHaveAttribute('tabindex','0');await expect(sash).toHaveAttribute('aria-label','Resize panel');
 const before=(await map.boundingBox())!;await sash.focus();const orientation=await sash.getAttribute('aria-orientation');await page.keyboard.press(orientation==='vertical'?'ArrowRight':'ArrowDown');
 await expect.poll(async()=>{const after=(await map.boundingBox())!;return orientation==='vertical'?Math.abs(after.width-before.width):Math.abs(after.height-before.height)}).toBeGreaterThan(5);
 await expect(map).toHaveAttribute('data-mount',mount!);
});


test('user layout lock is scoped and blocks docking until explicitly unlocked',async({page})=>{
 await page.goto('/?workbench');await page.getByRole('button',{name:'Lock layout'}).click();
 await expect(page.getByRole('button',{name:'Unlock layout'})).toHaveAttribute('aria-pressed','true');
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');await expect(page.getByRole('button',{name:'Dock right'})).toBeDisabled();
 await page.reload();await expect(page.getByRole('button',{name:'Unlock layout'})).toBeVisible();
 await page.getByRole('button',{name:'Unlock layout'}).click();await expect(page.getByRole('button',{name:'Dock right'})).toBeEnabled();
});


test('migrates a valid v1 layout into scoped v2 storage without asking user to clear data',async({page})=>{
 await page.goto('/?workbench');const scope={account:'a',project:'p1',workspace:'gis'};const v2=layoutKey(scope),v1=legacyLayoutKey(scope);
 await page.getByLabel('Panel',{exact:true}).selectOption('attributes');await page.getByRole('button',{name:'Open panel'}).click();
 await expect.poll(async()=>page.evaluate(k=>Boolean(JSON.parse(localStorage.getItem(k)||'{}').layout?.panels?.attributes),v2)).toBe(true);
 await page.evaluate(([newKey,oldKey])=>{const raw=localStorage.getItem(newKey)!;localStorage.setItem(oldKey,raw);localStorage.removeItem(newKey)},[v2,v1]);
 await page.reload();await expect(page.getByTestId('attributes-panel')).toBeVisible();
 await expect.poll(async()=>page.evaluate(([newKey,oldKey])=>localStorage.getItem(newKey)!==null&&localStorage.getItem(oldKey)===null,[v2,v1])).toBe(true);
});


test('Dockview fromJSON with reuseExistingPanels preserves renderer identity',async({page})=>{
 await page.goto('/?workbench');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByRole('button',{name:'Roundtrip layout'}).click();
 await expect(map).toBeVisible();await expect(map).toHaveAttribute('data-mount',mount!);await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
});


test('auto-hide moves a tool group to a persisted edge strip without remounting map',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench');const map=page.getByTestId('map-panel');const mount=await map.getAttribute('data-mount');
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');await page.getByRole('button',{name:'Auto-hide at edge'}).click();
 await expect(page.locator('.dv-edge-group')).toHaveCount(1);await expect(map).toHaveAttribute('data-mount',mount!);
 const key=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await expect.poll(async()=>page.evaluate(k=>Object.values(JSON.parse(localStorage.getItem(k)||'{}').layout?.edgeGroups??{}).some((e:any)=>e?.group?.views?.includes('layers')),key)).toBe(true);
 await page.reload();await expect(page.locator('.dv-edge-group')).toHaveCount(1);await expect(page.getByTestId('layers-panel')).toBeAttached();
 await page.getByLabel('Panel',{exact:true}).selectOption('layers');await page.getByRole('button',{name:'Pin from edge'}).click();
 await expect(page.locator('.dv-edge-group')).toHaveCount(0);await expect(page.getByTestId('layers-panel')).toBeVisible();
});
test('phone width collapses side docks to edge strips, restores them when widened and never persists the derived layout',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench');
 const map=page.getByTestId('map-panel');await expect(map).toBeVisible();const mount=await map.getAttribute('data-mount');
 await map.getByRole('button',{name:'Edit 0'}).click();
 const key=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await expect.poll(()=>page.evaluate(k=>localStorage.getItem(k),key)).not.toBeNull();await page.waitForTimeout(400);
 const saved=await page.evaluate(k=>localStorage.getItem(k),key);
 const wideLayers=(await page.getByTestId('layers-panel').boundingBox())!.width;
 await page.setViewportSize({width:390,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(2);
 await expect.poll(async()=>Math.round((await map.boundingBox())!.width)).toBeGreaterThanOrEqual(300);
 await page.waitForTimeout(500);expect(await page.evaluate(k=>localStorage.getItem(k),key)).toBe(saved);
 const overflow=await page.evaluate(()=>document.documentElement.scrollWidth-document.documentElement.clientWidth);expect(overflow).toBeLessThanOrEqual(1);
 await page.locator('.dv-edge-group .dv-tab',{hasText:'Layers'}).click();await expect(page.getByTestId('layers-panel')).toBeVisible();
 await page.setViewportSize({width:1280,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(0);
 await expect(page.getByTestId('layers-panel')).toBeVisible();await expect(page.getByTestId('inspector-panel')).toBeVisible();
 const layers=(await page.getByTestId('layers-panel').boundingBox())!,inspector=(await page.getByTestId('inspector-panel').boundingBox())!,mapBox=(await map.boundingBox())!;
 expect(layers.x).toBeLessThan(mapBox.x);expect(inspector.x).toBeGreaterThan(mapBox.x);
 await expect.poll(async()=>Math.abs((await page.getByTestId('layers-panel').boundingBox())!.width-wideLayers)).toBeLessThanOrEqual(24);
 await expect(map).toHaveAttribute('data-mount',mount!);await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
});
test('a locked phone viewport never overwrites the saved wide layout',async({page})=>{
 await page.setViewportSize({width:1280,height:800});
 await page.goto('/?workbench');
 const key=layoutKey({account:'a',project:'p1',workspace:'gis'});
 await expect.poll(()=>page.evaluate(k=>localStorage.getItem(k),key)).not.toBeNull();
 await page.getByRole('button',{name:'Lock layout'}).click();
 const saved=await page.evaluate(k=>localStorage.getItem(k),key);

 await page.setViewportSize({width:390,height:800});
 await expect(page.getByTestId('map-panel')).toBeVisible();
 await page.waitForTimeout(500);
 expect(await page.evaluate(k=>localStorage.getItem(k),key)).toBe(saved);

 await page.reload();
 await expect(page.getByRole('button',{name:'Unlock layout'})).toBeVisible();
 await page.waitForTimeout(500);
 expect(await page.evaluate(k=>localStorage.getItem(k),key)).toBe(saved);
});
test('opening directly at phone width keeps the wide layout for the next wide session',async({page})=>{
 await page.setViewportSize({width:390,height:800});await page.goto('/?workbench');
 await expect(page.getByTestId('map-panel')).toBeVisible();await expect(page.locator('.dv-edge-group')).toHaveCount(2);
 await page.waitForTimeout(500);
 const key=layoutKey({account:'a',project:'p1',workspace:'gis'});
 expect(await page.evaluate(k=>Object.keys(JSON.parse(localStorage.getItem(k)||'{}').layout?.edgeGroups??{}).length,key)).toBe(0);
 await page.setViewportSize({width:1280,height:800});await page.reload();
 await expect(page.getByTestId('layers-panel')).toBeVisible();await expect(page.locator('.dv-edge-group')).toHaveCount(0);
});
test('tab context menu paints above always-rendered panels and its actions are clickable',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench');
 await expect(page.getByTestId('inspector-panel')).toBeVisible();
 await page.locator('.dv-tab',{hasText:'Layers'}).first().click({button:'right'});
 const item=page.getByRole('menuitem',{name:'Maximize / restore'});
 expect(await item.evaluate(e=>{const r=e.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return e===hit||e.contains(hit)})).toBe(true);
 await item.click({timeout:3000});
 await expect(page.getByTestId('map-panel')).toBeHidden();await expect(page.getByTestId('layers-panel')).toBeVisible();
});
test('holding a sash does not persist or snap the layout until release',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench&studioPreset');const map=page.getByTestId('map-panel');await expect(map).toBeVisible();await page.waitForTimeout(400);
 await page.evaluate(()=>{const original=Storage.prototype.setItem;const writes:string[]=[];(window as any).__layoutWrites=writes;Storage.prototype.setItem=function(key,value){if(key.startsWith('ovg:workbench:')&&!key.endsWith(':locked'))writes.push(key);return original.call(this,key,value)}});
 const sash=page.locator('.dv-sash[aria-orientation="vertical"]').first();const b=(await sash.boundingBox())!;await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(800,b.y+b.height/2,{steps:10});await page.waitForTimeout(450);
 expect(await page.evaluate(()=>((window as any).__layoutWrites as string[]).length)).toBe(0);const held=(await map.boundingBox())!.width;await page.waitForTimeout(250);expect((await map.boundingBox())!.width).toBe(held);
 await page.mouse.up();await page.waitForTimeout(500);expect(Math.abs((await map.boundingBox())!.width-held)).toBeLessThanOrEqual(2);await expect.poll(()=>page.evaluate(()=>((window as any).__layoutWrites as string[]).length)).toBeGreaterThan(0);
});


test('preferred tool tabs keep the map usable without remounting the renderer',async({page})=>{
 await page.setViewportSize({width:1280,height:800});
 await page.goto('/?workbench&groupedTools');
 const map=page.getByTestId('map-panel');
 await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');
 await map.getByRole('button',{name:'Edit 0'}).click();
 const initialGroups=await page.locator('.dv-groupview').count();
 for(const id of ['tool-0','tool-1','tool-2','tool-3','tool-4','tool-5','result-1','result-2']){
  await page.getByLabel('Panel',{exact:true}).selectOption(id);
  await page.getByRole('button',{name:'Open panel'}).click();
  await expect(page.getByTestId(id+'-panel')).toBeVisible();
 }
 await expect.poll(()=>page.locator('.dv-groupview').count()).toBeLessThanOrEqual(initialGroups+1);
 const bounds=(await map.boundingBox())!;
 expect(bounds.width).toBeGreaterThanOrEqual(359);
 expect(bounds.height).toBeGreaterThanOrEqual(239);
 await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
 await page.getByLabel('Panel',{exact:true}).selectOption('tool-0');
 await page.getByRole('button',{name:'Open panel'}).click();
 await expect(page.getByTestId('tool-0-panel')).toBeVisible();
 await expect(map).toHaveAttribute('data-mount',mount!);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-document.documentElement.clientWidth)).toBeLessThanOrEqual(1);
});

test('phone-width header stays one row and opens the same tools under a disclosure',async({page})=>{
 await page.setViewportSize({width:390,height:800});await page.goto('/?frame');
 const header=page.locator('header.ovg-project-header'),toggle=page.getByRole('button',{name:'Công cụ',exact:true}),tool=page.getByRole('button',{name:'Công việc 3',exact:true});
 await expect(toggle).toHaveAttribute('aria-expanded','false');await expect(tool).toBeHidden();
 // Tool search stays one tap away in the closed header row (E17 spatial-mode smoke relies on it).
 const search=page.getByRole('button',{name:'Tìm công cụ',exact:true});
 await search.click();await expect(page.getByTestId('frame-event')).toHaveText('search');await expect(toggle).toHaveAttribute('aria-expanded','false');
 const closed=(await header.boundingBox())!.height;expect(closed).toBeLessThan(60);
 await toggle.click();await expect(toggle).toHaveAttribute('aria-expanded','true');
 await tool.click();await expect(page.getByTestId('frame-event')).toHaveText('tool 3');
 expect((await header.boundingBox())!.height).toBe(closed);
 await page.locator('summary[aria-label="Phím tắt"]').click();
 const inline=page.getByRole('button',{name:'Tắt phím tắt'});
 expect(await inline.evaluate(e=>{const r=e.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return e===hit||e.contains(hit)})).toBe(true);
 await tool.focus();await page.keyboard.press('Escape');
 await expect(toggle).toHaveAttribute('aria-expanded','false');await expect(toggle).toBeFocused();await expect(tool).toBeHidden();
 // A tap outside (the map, a panel) closes the row instead of leaving it over the map.
 await toggle.click();await expect(toggle).toHaveAttribute('aria-expanded','true');
 await page.mouse.click(200,700);await expect(toggle).toHaveAttribute('aria-expanded','false');await expect(tool).toBeHidden();
 await page.setViewportSize({width:1280,height:800});
 await expect(toggle).toBeHidden();await expect(tool).toBeVisible();
});

test('a tool opened at phone width becomes a readable drawer and explicit saves keep the wide layout',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench');
 const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 await page.setViewportSize({width:390,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(2);
 // Hosts save through persistableLayout (layout catalog, copy, export); it must never be the phone form.
 await page.getByRole('button',{name:'Read saved form'}).click();
 await expect(page.getByTestId('saved-edges')).not.toHaveText('');
 expect(await page.getByTestId('saved-edges').textContent()).not.toContain('layers');
 await page.getByRole('button',{name:'Toggle plugin'}).click();
 await page.getByLabel('Panel',{exact:true}).selectOption('plugin:survey:results');await page.getByRole('button',{name:'Open panel'}).click();
 const plugin=page.getByTestId('plugin:survey:results-panel');
 await expect(plugin).toBeVisible();
 await expect(page.locator('.dv-edge-group .dv-tab',{hasText:'Survey results'})).toBeVisible();
 // The drawer takes the room the map's 120px minimum leaves; it squeezed the tool to a sliver before.
 await expect.poll(async()=>Math.round((await plugin.boundingBox())!.width)).toBeGreaterThanOrEqual(200);
 expect(Math.round((await map.boundingBox())!.width)).toBeGreaterThanOrEqual(100);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-document.documentElement.clientWidth)).toBeLessThanOrEqual(1);
 await page.setViewportSize({width:1280,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(0);
 // It returns as a tab of the right-hand dock (the inactive tab's overlay stays hidden in place).
 const tab=page.locator('.dv-groupview .dv-tab',{hasText:'Survey results'});
 await expect.poll(async()=>{const t=(await tab.boundingBox())!,m=(await map.boundingBox())!;return t.x-(m.x+m.width)}).toBeGreaterThanOrEqual(-2);
});

test('phone drawers follow a loaded layout and reopened tools, and widening keeps separate groups',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?workbench&captureLayout');
 const map=page.getByTestId('map-panel');await expect(map).toBeVisible();
 const gridGroups=page.locator('.dv-grid-view .dv-groupview:not(.dv-edge-group .dv-groupview)');
 const wideGroups=await gridGroups.count();
 await page.getByRole('button',{name:'Capture layout'}).click();
 await page.setViewportSize({width:390,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(2);
 // A layout loaded while narrow (workspace switch, layout catalog) is phone-sized again, not docked beside the map.
 await page.getByRole('button',{name:'Restore captured layout'}).click();
 await expect(page.locator('.dv-edge-group')).toHaveCount(2);
 await expect.poll(async()=>Math.round((await map.boundingBox())!.width)).toBeGreaterThanOrEqual(300);
 // A tool closed and opened again on the phone is a new tool: it opens as a drawer.
 const openPlugin=async()=>{await page.getByLabel('Panel',{exact:true}).selectOption('plugin:survey:results');await page.getByRole('button',{name:'Open panel'}).click()};
 await page.getByRole('button',{name:'Toggle plugin'}).click();await openPlugin();
 await expect(page.locator('.dv-edge-group .dv-tab',{hasText:'Survey results'})).toBeVisible();
 await page.getByRole('button',{name:'Toggle plugin'}).click();
 await expect(page.getByTestId('plugin:survey:results-panel')).toHaveCount(0);
 await page.getByRole('button',{name:'Toggle plugin'}).click();await openPlugin();
 await expect(page.locator('.dv-edge-group .dv-tab',{hasText:'Survey results'})).toBeVisible();
 await page.getByRole('button',{name:'Toggle plugin'}).click();
 // Back to wide: every original side group returns as its own group, not merged into tabs.
 await page.setViewportSize({width:1280,height:800});
 await expect(page.locator('.dv-edge-group')).toHaveCount(0);
 await expect(gridGroups).toHaveCount(wideGroups);
});


test('persistent tools use their registered placement when opening a new layout',async({page})=>{
 await page.goto('/?workbench&persistentPlacement');
 const map=page.getByTestId('map-panel'),tool=page.getByTestId('processing-panel');
 await expect(map).toBeVisible();await expect(tool).toBeVisible();
 const m=await map.boundingBox(),t=await tool.boundingBox();
 expect(m&&t&&t.x>=m.x+m.width-2).toBeTruthy();
});


test('host panel requests respect locks and use the registered layout without replacing the map',async({page})=>{
 await page.goto('/?workbench&commandFocus');
 const map=page.getByTestId('map-panel'),attr=page.getByTestId('attributes-panel');
 const mount=await map.getAttribute('data-mount');
 await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByRole('button',{name:'Toggle lock'}).click();
 await page.getByRole('button',{name:'Open attributes via command'}).click();
 await expect(attr).toHaveCount(0);
 await page.getByRole('button',{name:'Toggle lock'}).click();
 await page.getByRole('button',{name:'Open attributes via command'}).click();
 await expect(attr).toBeVisible();
 const m=await map.boundingBox(),a=await attr.boundingBox();
 expect(m&&a&&a.y>=m.y+m.height-2).toBeTruthy();
 await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
});


test('switching work areas keeps the mounted map and restores each saved layout',async({page})=>{
 await page.goto('/?workbench&areaLayout&commandFocus');
 const map=page.getByTestId('map-panel');
 await expect(map).toBeVisible();
 const mount=await map.getAttribute('data-mount');
 await map.getByRole('button',{name:'Edit 0'}).click();
 await page.getByRole('button',{name:'Open attributes via command'}).click();
 await expect(page.getByTestId('attributes-panel')).toBeVisible();
 const gisKey=layoutKey({account:'a',project:'p1',workspace:'gis'});
 const dataKey=layoutKey({account:'a',project:'p1',workspace:'gis:data'});
 await expect.poll(()=>page.evaluate(k=>localStorage.getItem(k),gisKey)).not.toBeNull();
 await page.getByRole('button',{name:'Switch area'}).click();
 await expect.poll(()=>page.evaluate(k=>localStorage.getItem(k),dataKey)).not.toBeNull();
 await page.getByRole('button',{name:'Switch area'}).click();
 await expect(map).toHaveAttribute('data-mount',mount!);
 await expect(map.getByRole('button',{name:'Edit 1'})).toBeVisible();
 await expect(page.getByTestId('attributes-panel')).toBeVisible();
});

test('context toolbar executes registered primary and overflow commands only',async({page})=>{
 await page.goto('/?frame&contextToolbar');
 await expect(page.getByRole('toolbar',{name:'Công cụ dữ liệu'})).toBeVisible();
 await expect(page.getByText('UNAVAILABLE',{exact:true})).toHaveCount(0);
 await page.getByRole('button',{name:'Lớp',exact:true}).click();
 await expect(page.getByTestId('frame-event')).toHaveText('LAYERS');
 await page.getByRole('button',{name:'Thêm công cụ Nguồn dữ liệu'}).click();
 await expect(page.getByText('Tạo lớp',{exact:true})).toBeVisible();
 await page.getByText('Tạo lớp',{exact:true}).click();
 await expect(page.getByTestId('frame-event')).toHaveText('NEWLAYER');
});
