import {test,expect,type Locator} from '@playwright/test';

const z=(l:Locator)=>l.evaluate(e=>Number(getComputedStyle(e).zIndex));

test('modeless windows keep the map usable, close on Escape only while focused and return focus',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 const open=page.getByRole('button',{name:'Mở thuộc tính'});await open.click();
 const win=page.getByRole('dialog',{name:'Thuộc tính lớp'});
 await expect(win).toHaveAttribute('aria-modal','false');await expect(win).toBeFocused();
 const host=page.locator('[data-surface-id="demo.properties"]');
 await expect(host).toHaveAttribute('data-surface','modeless');await expect(page.locator('.live-shade')).toHaveCount(0);
 // No backdrop, no trap: the map behind stays clickable and the window stays open.
 await page.getByRole('button',{name:'Chọn đối tượng'}).click();
 await expect(page.getByTestId('map-hits')).toHaveText('1');await expect(win).toBeVisible();
 // Escape outside the window is not the window's key.
 await page.keyboard.press('Escape');await expect(win).toBeVisible();
 // Typing in the window, then Escape closes it and focus returns to its opener.
 await win.getByLabel('Tên lớp').fill('Nhà');await page.keyboard.press('Escape');
 await expect(win).toBeHidden();await expect(open).toBeFocused();
});

test('modeless windows cascade, stack by activation and move by the title bar',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 await page.getByRole('button',{name:'Mở thuộc tính'}).click();await page.getByRole('button',{name:'Mở thống kê'}).click();
 const a=page.locator('[data-surface-id="demo.properties"]'),b=page.locator('[data-surface-id="demo.statistics"]');
 const boxA=(await a.boundingBox())!,boxB=(await b.boundingBox())!;expect(boxB.y).toBeGreaterThan(boxA.y);
 await expect(b).toHaveAttribute('data-surface-active','');expect(await z(b)).toBeGreaterThan(await z(a));
 await a.locator('header h2').click(); // the cascaded window covers A's body; its title bar stays reachable
 await expect(a).toHaveAttribute('data-surface-active','');expect(await z(a)).toBeGreaterThan(await z(b));
 // Bounded band: activation never escalates past the floating band.
 expect(await z(a)).toBeLessThan(await page.evaluate(()=>Number(getComputedStyle(document.documentElement).getPropertyValue('--ovg-z-modal'))));
 const bar=a.locator('header'),start=(await bar.boundingBox())!;
 await page.mouse.move(start.x+40,start.y+12);await page.mouse.down();await page.mouse.move(start.x-160,start.y+92,{steps:6});await page.mouse.up();
 const moved=(await a.boundingBox())!;expect(moved.x).toBeLessThan(boxA.x-150);expect(moved.y).toBeGreaterThan(boxA.y+70);
});

test('a confirmation opened from a modeless window blocks, owns Escape and gives focus back',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 await page.getByRole('button',{name:'Mở thuộc tính'}).click();
 const win=page.getByRole('dialog',{name:'Thuộc tính lớp'}),remove=win.getByRole('button',{name:'Xóa lớp'});await remove.click();
 const confirm=page.getByRole('dialog',{name:'Xác nhận xóa lớp'});
 await expect(confirm).toHaveAttribute('aria-modal','true');await expect(confirm).toBeFocused();
 await expect(page.locator('.live-shade[data-surface=modal]')).toBeVisible();
 // The backdrop covers the map: a click there does not reach it, and cancels the decision.
 await page.mouse.click(60,700);await expect(page.getByTestId('map-hits')).toHaveText('0');await expect(confirm).toBeHidden();await expect(win).toBeVisible();
 await remove.click();await expect(confirm).toBeFocused();
 // Escape closes only the confirmation; the modeless window and its opener keep focus.
 await page.keyboard.press('Escape');await expect(confirm).toBeHidden();await expect(win).toBeVisible();await expect(remove).toBeFocused();
 await page.keyboard.press('Escape');await expect(win).toBeHidden();
});

test('a window slot that turns modal leaves the floating band, and a modeless edge follows the pointer',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 await page.getByRole('button',{name:'Mở thuộc tính'}).click();
 const win=page.getByRole('dialog',{name:'Thuộc tính lớp'}),edge=win.getByRole('separator',{name:'Chiều rộng cửa sổ'});
 const before=(await win.boundingBox())!,e=(await edge.boundingBox())!;
 expect(Math.abs(e.x-before.x)).toBeLessThanOrEqual(8); // the width handle is the free (left) edge
 await page.mouse.move(e.x+e.width/2,e.y+e.height/2);await page.mouse.down();await page.mouse.move(e.x+e.width/2-100,e.y+e.height/2,{steps:5});await page.mouse.up();
 const after=(await win.boundingBox())!;
 expect(Math.abs(after.width-before.width-100)).toBeLessThanOrEqual(3);expect(Math.abs(after.x-(before.x-100))).toBeLessThanOrEqual(3);
 await page.getByRole('button',{name:'Mở thống kê'}).click();
 await page.getByRole('dialog',{name:'Thống kê'}).getByRole('button',{name:'Tính trường'}).click();
 const modal=page.locator('[data-surface-id="demo.calculator"]');
 await expect(modal).toHaveAttribute('data-surface','modal');await expect(modal).not.toHaveAttribute('data-surface-active','');
 const zModal=await page.evaluate(()=>Number(getComputedStyle(document.documentElement).getPropertyValue('--ovg-z-modal')));
 expect(await z(modal)).toBe(zModal);
 // The modal covers the modeless window: its backdrop takes the click.
 await page.mouse.click(1270,790);await expect(page.getByRole('dialog',{name:'Tính trường'})).toBeHidden();
});

test('a modal whose field takes autofocus still returns focus to its opener',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 const open=page.getByRole('button',{name:'Hệ tọa độ'});await open.click();
 await expect(page.getByRole('searchbox',{name:'Lọc hệ tọa độ'})).toBeFocused();
 await page.keyboard.press('Escape');await expect(page.getByRole('dialog',{name:'Chọn hệ tọa độ'})).toBeHidden();
 await expect(open).toBeFocused();
});

test('disclosure popovers close on an outside pointer and on Escape, returning focus to the summary',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 const pop=page.locator('details[data-surface=popover]'),summary=pop.locator('summary');
 await summary.click();await expect(pop).toHaveAttribute('open','');
 await page.getByRole('button',{name:'Chọn đối tượng'}).click();await expect(pop).not.toHaveAttribute('open','');
 await expect(page.getByTestId('map-hits')).toHaveText('1'); // the outside click still reaches the map
 await summary.click();await pop.getByRole('button',{name:'Bố cục mặc định'}).focus();await page.keyboard.press('Escape');
 await expect(pop).not.toHaveAttribute('open','');await expect(summary).toBeFocused();
});

test('Escape inside a popover of a modeless window closes the popover, not the window',async({page})=>{
 await page.setViewportSize({width:1280,height:800});await page.goto('/?windows');
 await page.getByRole('button',{name:'Mở thuộc tính'}).click();
 const win=page.getByRole('dialog',{name:'Thuộc tính lớp'}),pop=win.locator('details[data-surface=popover]');
 await pop.locator('summary').click();await pop.getByRole('button',{name:'Đơn giản'}).focus();
 await page.keyboard.press('Escape');await expect(pop).not.toHaveAttribute('open','');await expect(win).toBeVisible();
 await page.keyboard.press('Escape');await expect(win).toBeHidden();
});

test('on a phone, a modeless window is a bottom sheet and a confirmation a bottom sheet decision',async({page})=>{
 await page.setViewportSize({width:390,height:844});await page.goto('/?windows');
 await page.getByRole('button',{name:'Mở thuộc tính'}).click();
 const sheet=page.getByRole('dialog',{name:'Thuộc tính lớp'}),box=(await sheet.boundingBox())!;
 expect(box.x).toBe(0);expect(Math.round(box.width)).toBe(390);expect(Math.round(box.y+box.height)).toBe(844);expect(box.height).toBeLessThanOrEqual(844*.7+1);
 // The upper map stays visible above the sheet and nothing overflows sideways.
 expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
 await expect(sheet.getByRole('separator')).toHaveCount(0);
 // Title-bar drag does not move a sheet.
 const bar=(await sheet.locator('header').boundingBox())!;
 await page.mouse.move(bar.x+60,bar.y+10);await page.mouse.down();await page.mouse.move(bar.x+10,bar.y-200,{steps:4});await page.mouse.up();
 expect(Math.round((await sheet.boundingBox())!.y)).toBe(Math.round(box.y));
 await sheet.getByRole('button',{name:'Xóa lớp'}).click();
 const confirm=page.getByRole('dialog',{name:'Xác nhận xóa lớp'}),c=(await confirm.boundingBox())!;
 expect(c.x).toBe(0);expect(Math.round(c.width)).toBe(390);expect(Math.round(c.y+c.height)).toBe(844);
 const cancel=confirm.getByRole('button',{name:'Hủy'}),cb=(await cancel.boundingBox())!;expect(cb.y+cb.height).toBeLessThanOrEqual(844);
});
