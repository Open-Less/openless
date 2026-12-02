import { expect, test, type Page } from '@playwright/test';
import type { AskEntrySettingsFixture } from './fixtures/ask-entry-settings';
import { settleNavigation } from './support/navigation';
import { fixtureOrigin } from './support/server';

declare global {
  interface Window {
    askEntrySettingsFixture: AskEntrySettingsFixture;
  }
}

const fixture = `${fixtureOrigin}/e2e/fixtures/ask-entry-settings.html`;

test('Ask entry and history settings are hidden during the temporary product hold', async ({ page }) => {
  await page.goto(fixture);
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await settleNavigation(page);
  await expect(page.locator('[data-ol-general-entry="askEntry"]')).toHaveCount(0);
  await expect(page.locator('[data-ol-general-entry="askHistory"]')).toHaveCount(0);
});

test('context permissions can be switched off again and retain their committed state', async ({ page }) => {
  await page.goto(fixture);
  await openAskSettings(page);
  const context = page.getByRole('switch', { name: 'Share desktop app names with Ask' });
  const browser = page.getByRole('switch', { name: 'Current browser tab', exact: true });
  const voice = page.getByRole('switch', { name: 'Recent voice text', exact: true });
  await browser.click(); await expect(browser).toBeChecked();
  await browser.click(); await expect(browser).not.toBeChecked();
  await voice.click(); await expect(voice).toBeChecked();
  await voice.click(); await expect(voice).not.toBeChecked();
  await context.click(); await expect(context).not.toBeChecked();
  await context.click(); await expect(context).toBeChecked();
  await context.click(); await expect(context).not.toBeChecked();
  await page.reload(); await openAskSettings(page);
  await expect(context).not.toBeChecked();
  await expect(browser).not.toBeChecked();
  await expect(voice).not.toBeChecked();
});

test('a deferred permission save keeps neighbouring switches steady and recovers from failure', async ({ page }) => {
  await page.goto(`${fixture}?deferPermissions`);
  await openAskSettings(page);
  const browser = page.getByRole('switch', { name: 'Current browser tab', exact: true });
  const voice = page.getByRole('switch', { name: 'Recent voice text', exact: true });
  const opacity = () => voice.evaluate((node) => getComputedStyle(node).opacity);
  const before = await opacity();
  await browser.click();
  await expect(browser).toBeChecked();
  await expect(browser).toHaveAttribute('aria-busy', 'true');
  expect(await opacity()).toBe(before);
  await voice.press('Space');
  expect(await page.evaluate(() => window.askEntrySettingsFixture.permissionWrites.length)).toBe(1);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(true));
  await expect(browser).not.toBeChecked();
  await expect(browser).not.toHaveAttribute('aria-busy', 'true');
  expect(await opacity()).toBe(before);
  await browser.click();
  await page.evaluate(() => window.askEntrySettingsFixture.finish(false));
  await expect(browser).toBeChecked();
  await expect(browser).not.toHaveAttribute('aria-busy', 'true');
  await browser.click();
  await page.evaluate(() => window.askEntrySettingsFixture.finish(false));
  await expect(browser).not.toBeChecked();
});

async function openAskSettings(page: Page) {
  await page.evaluate(() => window.askEntrySettingsFixture.openControls());
  await expect(page.getByRole('heading', { name: 'Ask Anything', exact: true })).toBeVisible();
}

async function openIntentRouting(page: Page) {
  await page.evaluate(() => window.askEntrySettingsFixture.closeControls());
  await page.getByRole('button', { name: 'Advanced features', exact: true }).click();
  await settleNavigation(page);
  await page.locator('[data-ol-advanced-entry="intentRouting"]').click();
  await settleNavigation(page);
}

test('split preferences preserve each other, exclusive intent modes, and reload', async ({ page }) => {
  await page.goto(fixture);
  await openAskSettings(page);
  const autoVoice = page.getByRole('switch', { name: 'Auto-start voice', exact: true });
  const separate = page.getByRole('switch', { name: 'Independent model · Beta', exact: true });
  const mainTool = page.getByRole('switch', { name: 'Main model tool · Beta', exact: true });
  const semantic = page.getByRole('switch', { name: 'Semantic hybrid', exact: true });
  await expect(autoVoice).toBeChecked();
  await expect(separate).toHaveCount(0);
  await expect(page.getByRole('switch', { name: 'Save history' })).toBeChecked();
  await expect(
    page.getByRole('switch', { name: 'Share desktop app names with Ask' }),
  ).toBeChecked();

  await autoVoice.click();
  await expect(autoVoice).not.toBeChecked();
  await autoVoice.click();
  await expect(autoVoice).toBeChecked();
  await autoVoice.click();
  await expect(autoVoice).not.toBeChecked();
  await openIntentRouting(page);
  await expect(separate).toBeChecked();
  await expect(mainTool).not.toBeChecked();
  await separate.click();
  await expect(separate).not.toBeChecked();
  await expect(mainTool).not.toBeChecked();
  await expect(semantic).toBeChecked();
  await mainTool.click();
  await expect(mainTool).toBeChecked();
  await expect(separate).not.toBeChecked();
  expect(await page.evaluate(() => window.askEntrySettingsFixture.writes)).toEqual([
    { autoVoiceOnOpen: false },
    { autoVoiceOnOpen: true },
    { autoVoiceOnOpen: false },
    { intentMode: 'semanticHybrid' },
    { intentMode: 'mainModelTool' },
  ]);

  await page.reload();
  await openAskSettings(page);
  await expect(autoVoice).not.toBeChecked();
  await openIntentRouting(page);
  await expect(mainTool).toBeChecked();
  await expect(separate).not.toBeChecked();
  await mainTool.click();
  await expect(mainTool).not.toBeChecked();
  await expect(semantic).toBeChecked();
  await separate.click();
  await expect(separate).toBeChecked();
  await expect(mainTool).not.toBeChecked();
  await page.screenshot({ path: test.info().outputPath('intent-routing.png') });
});

test('keyboard can reach hints and switches without showing inline explanations', async ({
  page,
}) => {
  await page.goto(fixture);
  await openAskSettings(page);
  const voiceLabel = page.getByRole('button', { name: 'Auto-start voice', exact: true });
  const voiceSwitch = page.getByRole('switch', { name: 'Auto-start voice', exact: true });
  const tooltip = page.getByRole('tooltip');
  await voiceLabel.hover();
  await expect(tooltip).toContainText('recording key plus Space');
  await page.keyboard.press('Escape');
  await expect(tooltip).toBeHidden();
  await voiceSwitch.focus();
  await page.keyboard.press('Shift+Tab');
  await expect(voiceLabel).toBeFocused();
  await expect(tooltip).toBeVisible();
  await expect(voiceLabel).toHaveAttribute('aria-describedby', (await tooltip.getAttribute('id'))!);
  await page.keyboard.press('Escape');
  await expect(tooltip).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Ask Anything', exact: true })).toBeVisible();
  await page.keyboard.press('Tab');
  await expect(voiceSwitch).toBeFocused();
  await page.keyboard.press('Space');
  await expect(voiceSwitch).not.toBeChecked();
  await expect(page.locator('.ol-setting-row-description:visible')).toHaveCount(0);
});

test('browser and voice-text permissions are separate opt-ins and persist independently', async ({ page }) => {
  await page.goto(fixture);
  await openAskSettings(page);
  const browser = page.getByRole('switch', { name: 'Current browser tab', exact: true });
  const voice = page.getByRole('switch', { name: 'Recent voice text', exact: true });
  await expect(browser).not.toBeChecked();
  await expect(voice).not.toBeChecked();
  await expect(page.getByRole('switch', { name: 'Save history' })).toBeChecked();
  await browser.click();
  await expect(browser).toBeChecked();
  await expect(voice).not.toBeChecked();
  await voice.click();
  await expect(voice).toBeChecked();
  await browser.click();
  await expect(browser).not.toBeChecked();
  await page.reload();
  await openAskSettings(page);
  await expect(browser).not.toBeChecked();
  await expect(voice).toBeChecked();
});

test('a failed pending save reports a notice and preserves committed values', async ({ page }) => {
  await page.goto(`${fixture}?defer`);
  await openAskSettings(page);
  const voice = page.getByRole('switch', { name: 'Auto-start voice', exact: true });
  const separate = page.getByRole('switch', { name: 'Independent model · Beta', exact: true });
  const mainTool = page.getByRole('switch', { name: 'Main model tool · Beta', exact: true });
  await voice.click();
  await expect(voice).toBeChecked();
  await expect(voice).toBeDisabled();
  await expect
    .poll(() => page.evaluate(() => window.askEntrySettingsFixture.hasPendingWrite()))
    .toBe(true);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(true));
  await expect(page.getByRole('alert')).toContainText('Could not save Ask settings');
  await expect(voice).toBeChecked();
  await expect(voice).toBeEnabled();
  await openIntentRouting(page);
  await mainTool.click();
  await expect(separate).toHaveAttribute('aria-disabled', 'true');
  expect(await separate.evaluate((node) => node.matches(':disabled'))).toBe(false);
  await expect
    .poll(() => page.evaluate(() => window.askEntrySettingsFixture.hasPendingWrite()))
    .toBe(true);
  await openAskSettings(page);
  await expect(mainTool).toHaveCount(0);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(false));
  await openIntentRouting(page);
  await expect(mainTool).toBeChecked();
  await openAskSettings(page);
  await expect(voice).toBeChecked();
});

test('a native read failure requires explicit, committed recovery', async ({ page }) => {
  await page.goto(`${fixture}?failRead&defer`);
  await openAskSettings(page);
  const restore = page.getByRole('button', { name: 'Restore Defaults', exact: true });
  const autoVoice = page.getByRole('switch', { name: 'Auto-start voice', exact: true });
  await expect(page.getByRole('alert')).toContainText('Could not load Ask settings');
  await expect(autoVoice).toHaveCount(0);
  expect(await page.evaluate(() => window.askEntrySettingsFixture.writes)).toEqual([]);

  await restore.click();
  await expect(restore).toBeDisabled();
  await expect
    .poll(() => page.evaluate(() => window.askEntrySettingsFixture.hasPendingWrite()))
    .toBe(true);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(true));
  await expect(page.getByRole('alert')).toContainText('Could not save Ask settings');
  await expect(autoVoice).toHaveCount(0);
  await expect(restore).toBeEnabled();

  await restore.click();
  await expect
    .poll(() => page.evaluate(() => window.askEntrySettingsFixture.hasPendingWrite()))
    .toBe(true);
  await expect(autoVoice).toHaveCount(0);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(false));
  await expect(autoVoice).toBeChecked();
  await expect(restore).toHaveCount(0);
  await expect(page.getByRole('alert')).toHaveCount(0);
  expect(await page.evaluate(() => window.askEntrySettingsFixture.writes)).toEqual([
    { autoVoiceOnOpen: true, intentMode: 'separateModel' },
    { autoVoiceOnOpen: true, intentMode: 'separateModel' },
  ]);

  await page.reload();
  await openAskSettings(page);
  await expect(autoVoice).toBeChecked();
  await expect(restore).toHaveCount(0);
  await openIntentRouting(page);
  await expect(page.getByRole('switch', { name: 'Independent model · Beta', exact: true })).toBeChecked();
});


test('intent routing preserves neighbouring switch appearance during a deferred failed save', async ({ page }) => {
  await page.goto(`${fixture}?defer`);
  await openIntentRouting(page);
  const semantic = page.getByRole('switch', { name: 'Semantic hybrid', exact: true });
  const mainTool = page.getByRole('switch', { name: 'Main model tool · Beta', exact: true });
  const independent = page.getByRole('switch', { name: 'Independent model · Beta', exact: true });
  const appearance = () => mainTool.evaluate((node) => {
    const style = getComputedStyle(node);
    return { opacity: style.opacity, color: style.color, disabled: node.matches(':disabled'), bounds: node.getBoundingClientRect().toJSON() };
  });
  const before = await appearance();
  await semantic.click();
  await expect.poll(() => page.evaluate(() => window.askEntrySettingsFixture.hasPendingWrite())).toBe(true);
  expect(await appearance()).toEqual(before);
  await independent.press('Space');
  expect(await page.evaluate(() => window.askEntrySettingsFixture.writes.length)).toBe(1);
  await page.evaluate(() => window.askEntrySettingsFixture.finish(true));
  await expect(independent).toBeChecked();
  await expect(mainTool).not.toBeChecked();
  expect(await appearance()).toEqual(before);
});


test('permissions check once per entry and only recheck focus after opening system settings', async ({ page }) => {
  await page.goto(fixture);
  await page.getByRole('button', { name: 'Permissions & data', exact: true }).click();
  await settleNavigation(page);
  const reads = () => page.evaluate(() => window.askEntrySettingsFixture.microphoneReads());
  await expect.poll(reads).toBe(1);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  expect(await reads()).toBe(1);
  await page.getByRole('button', { name: 'Open System Settings', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.askEntrySettingsFixture.settingsOpened())).toBe(1);
  const beforeReturn = await reads();
  await page.evaluate(() => {
    window.askEntrySettingsFixture.grantMicrophone();
    window.dispatchEvent(new Event('focus'));
  });
  await expect.poll(reads).toBe(beforeReturn + 1);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  expect(await reads()).toBe(beforeReturn + 1);
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await settleNavigation(page);
  await page.getByRole('button', { name: 'Permissions & data', exact: true }).click();
  await expect.poll(reads).toBe(beforeReturn + 2);
});
