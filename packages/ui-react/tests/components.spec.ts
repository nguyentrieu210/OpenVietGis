import {test,expect} from '@playwright/test';
test('dialog focus, labelled fields, Escape, restore and fixed footer',async({page})=>{
 await page.goto('/');const trigger=page.getByRole('button',{name:'Open dialog'});await trigger.click();
 const dialog=page.getByRole('dialog',{name:'Layer properties'});await expect(dialog).toBeVisible();
 await expect(dialog.getByLabel('Layer name')).toHaveAttribute('aria-invalid','true');
 await expect.poll(()=>dialog.evaluate(el=>el.contains(document.activeElement))).toBe(true);
 for(const key of [...Array(9).fill('Tab'),...Array(9).fill('Shift+Tab')]){await page.keyboard.press(key);await expect.poll(()=>dialog.evaluate(el=>el.contains(document.activeElement))).toBe(true)}
 await page.keyboard.press('Escape');await expect(dialog).toBeHidden();await expect(trigger).toBeFocused();
 await trigger.click();await dialog.getByRole('button',{name:'Save'}).click();await expect(dialog).toBeHidden();
});
test('menu selection, disabled command, popover, tooltip, tabs and toggles',async({page})=>{
 await page.goto('/');await page.getByRole('button',{name:'Actions menu'}).click();
 await expect(page.getByRole('menuitem',{name:'Forbidden command'})).toHaveAttribute('aria-disabled','true');
 await page.getByRole('menuitem',{name:'Run command'}).click();await expect(page.getByLabel('Last action')).toHaveText('run');
 await page.getByRole('button',{name:'Options'}).click();await expect(page.getByText('Options panel')).toBeVisible();await page.keyboard.press('Escape');await expect(page.getByText('Options panel')).toBeHidden();
 await page.getByRole('button',{name:'Help'}).hover();await expect(page.getByRole('tooltip')).toHaveText('Map information');
 await page.getByRole('checkbox',{name:'Select layer'}).click();await expect(page.getByRole('checkbox',{name:'Select layer'})).toBeChecked();
 await page.getByRole('switch',{name:'Show layer'}).click();await expect(page.getByRole('switch',{name:'Show layer'})).toBeChecked();
 await page.getByRole('tab',{name:'Map'}).focus();await page.keyboard.press('ArrowRight');await page.keyboard.press('Enter');await expect(page.getByRole('tabpanel',{name:'Attributes'})).toBeVisible();
});
for(const width of [360,390,768,1024,1440,1920])test('dialog overflow '+width,async({page})=>{
 await page.setViewportSize({width,height:640});await page.goto('/');await page.getByRole('button',{name:'Open dialog'}).click();const d=page.getByRole('dialog');await expect(d).toBeVisible();const box=await d.boundingBox();expect(box!.x).toBeGreaterThanOrEqual(0);expect(box!.x+box!.width).toBeLessThanOrEqual(width+1);await expect(d.getByRole('button',{name:'Save'})).toBeInViewport();expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
 const table=d.locator('.ovg-v2-table-scroll');expect(await table.evaluate(el=>el.scrollWidth>=el.clientWidth)).toBe(true);
});
test('dark portal tokens and actual disabled menu protection',async({page})=>{
 await page.goto('/');await page.getByRole('button',{name:'Dark'}).click();await page.getByRole('button',{name:'Open dialog'}).click();const d=page.getByRole('dialog');await expect(d).toHaveCSS('background-color','rgb(32, 43, 52)');await page.keyboard.press('Escape');
 await page.getByRole('button',{name:'Actions menu'}).click();const denied=page.getByRole('menuitem',{name:'Forbidden command'});await denied.focus();await page.keyboard.press('Enter');await expect(page.getByLabel('Last action')).toHaveText('none');
});
test('compat adapters delegate to canonical primitives and preserve form, tab and scroll ref contracts',async({page})=>{
 await page.goto('/?compat');await page.getByLabel('Name',{exact:true}).fill('Layer');
 const ordinary=page.getByRole('button',{name:'Ordinary'});await expect(ordinary).toHaveClass(/ovg-v2-button/);await ordinary.click();await expect(page.getByLabel('Submissions')).toHaveText('0');
 await page.getByRole('button',{name:'Save'}).click();await expect(page.getByLabel('Submissions')).toHaveText('1');
 await page.getByRole('tab',{name:'Map'}).focus();await page.keyboard.press('ArrowRight');await expect(page.getByRole('tab',{name:'Attributes'})).toHaveAttribute('aria-selected','true');await expect(page.getByLabel('Active tab')).toHaveText('b');
 await page.keyboard.press('Home');await expect(page.getByLabel('Active tab')).toHaveText('a');
 await page.getByRole('button',{name:'Scroll table'}).click();expect(await page.locator('.ovg-ui-table-scroll').evaluate(el=>el.scrollLeft)).toBe(100);
});

test('hosted dialogs share focus ownership, nested escape and nonmodal dock lifecycle',async({page})=>{
 await page.goto('/?hosted');const trigger=page.getByRole('button',{name:'Open hosted'});
 await page.getByRole('button',{name:'Toggle dock'}).click();const dock=page.getByRole('dialog',{name:'Docked tools'});await expect(dock).toHaveAttribute('aria-modal','false');await page.keyboard.press('Escape');await expect(dock).toBeVisible();
 await trigger.click();const dialog=page.getByRole('dialog',{name:'Hosted project'});await expect(dialog).toBeFocused();await page.getByLabel('Project name').fill('Draft');
 await dialog.getByRole('button',{name:'Toggle resize'}).click();await page.keyboard.press('Escape');await expect(dialog).toBeVisible();await dialog.getByRole('button',{name:'Toggle resize'}).click();
 const confirm=dialog.getByRole('button',{name:'Confirm',exact:true});await confirm.click();const child=page.getByRole('dialog',{name:'Confirm project'});await expect(child).toBeFocused();await page.keyboard.press('Tab');await expect(child.getByRole('button',{name:'Cancel'})).toBeFocused();
 await page.keyboard.press('Escape');await expect(child).toBeHidden();await expect(confirm).toBeFocused();await expect(page.getByLabel('Project name')).toHaveValue('Draft');
 await page.keyboard.press('Escape');await expect(dialog).toBeHidden();await expect(trigger).toBeFocused();await expect(dock).toBeVisible();
});
