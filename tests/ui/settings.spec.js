import { expect, test } from '@playwright/test';
import { join } from 'node:path';
import { mkdirSync, rmdirSync, writeFileSync } from 'node:fs';
import { graphql, operation, startLibrary, stopLibraries, wave } from './library.js';

test.afterAll(stopLibraries);

test.use({ hasTouch: true });

async function admin(page) {
  await page.getByRole('button', { name: 'Admin', exact: true }).click();
  return page.getByRole('dialog', { name: 'Admin' });
}

async function choose(dialog, name) {
  const choice = dialog.getByRole('radio', { name, exact: true });
  await choice.click();
  await expect(choice).toBeChecked();
}

test('saves the shared playlist setting and reports a failed write', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1);
  await page.goto(url);
  const checkbox = (await admin(page)).getByRole('checkbox', { name: 'Start playback immediately' });
  await expect(checkbox).not.toBeChecked();

  const settings = join(home, '.config/hibari/delivery.toml');
  mkdirSync(settings);
  await checkbox.click();
  await expect(page.getByRole('alert')).toHaveText('Could not save playlist settings.');
  await expect(checkbox).not.toBeChecked();
  rmdirSync(settings);

  await checkbox.click();
  await expect(checkbox).toBeChecked();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.reload();
  await expect((await admin(page)).getByRole('checkbox', { name: 'Start playback immediately' })).toBeChecked();
});

test('applies the selected bitrate and keeps existing tabs independent', async ({ page, context }) => {
  const { url } = await startLibrary('mp3', 2, 20);
  const other = await context.newPage();
  await other.goto(url);
  await other.locator('.track').first().click();
  await expect(other.locator('#format')).toHaveText('MP3');
  await page.goto(url);
  await page.locator('.track').first().click();
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0.5);
  const position = await media.evaluate(node => node.currentTime);
  const dialog = await admin(page);
  const bitrate = dialog.getByRole('button', { name: 'Bitrate', exact: true });
  await expect(bitrate).toHaveText('192 kbps');
  const requests = [];
  page.on('response', response => {
    if (operation('mutation ConfigurePlayback')(response)) requests.push(response.request().postDataJSON().variables.input.audio);
  });
  await bitrate.press('Enter');
  await expect(dialog.getByRole('option', { selected: true })).toHaveText('192 kbps');
  await page.keyboard.press('ArrowDown');
  await expect(dialog.getByRole('option', { name: '224 kbps' })).toBeFocused();
  await expect(bitrate).toHaveText('192 kbps');
  expect(requests).toHaveLength(0);
  await page.keyboard.press('Enter');
  await expect(bitrate).toHaveText('224 kbps');
  await expect(dialog.getByRole('listbox')).toHaveCount(0);
  await expect.poll(() => requests.length).toBe(1);
  await expect.poll(() => media.evaluate(node => node.currentSrc)).toContain('/mp3-cbr-224?seekable=true');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
  await choose(dialog, 'VBR');
  await expect(dialog.getByRole('button', { name: 'Quality' })).toHaveText('V2');
  await expect.poll(() => media.evaluate(node => node.currentSrc)).toContain('/mp3-vbr-2');
  await choose(dialog, 'Opus (Ogg)');
  await expect(dialog.getByRole('button', { name: 'Target bitrate' })).toHaveText('128 kbps');
  await expect(page.locator('#format')).toHaveText('OPUS');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
  await choose(dialog, 'CBR');
  await expect.poll(() => media.evaluate(node => node.currentSrc)).toContain('/opus-cbr-128');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
  await dialog.getByRole('button', { name: 'Close admin' }).click();
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(media).toHaveJSProperty('paused', true);
  const paused = await media.evaluate(node => node.currentTime);
  await choose(await admin(page), 'Original');
  await expect(dialog.getByRole('button', { name: 'Bitrate' })).toHaveCount(0);
  await expect(dialog.getByRole('slider', { name: 'Crossfade' })).toHaveAttribute('aria-valuetext', 'Off');
  await expect(page.locator('#format')).toHaveText('WAV');
  await expect.poll(() => media.evaluate((node, previous) => Math.abs(node.currentTime - previous), paused)).toBeLessThan(0.1);
  await expect(media).toHaveJSProperty('paused', true);
  await expect(other.locator('#format')).toHaveText('MP3');
  await expect((await admin(other)).getByRole('radio', { name: 'MP3' })).toBeChecked();
  const fresh = await context.newPage();
  await fresh.goto(url);
  await expect((await admin(fresh)).getByRole('radio', { name: 'Original' })).toBeChecked();
});

test('the bitrate menu fills Playback and stays usable on a narrow touch screen', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.setViewportSize({ width: 320, height: 540 });
  await page.goto(url);
  const dialog = await admin(page);
  const trigger = dialog.getByRole('button', { name: 'Bitrate', exact: true });
  await trigger.tap();
  const list = dialog.getByRole('listbox');
  await expect(list.getByRole('option')).toHaveText(
    [64, 80, 96, 112, 128, 160, 192, 224, 256, 320].map(rate => rate + ' kbps')
  );
  await expect.poll(() => list.evaluate(menu => {
    const popup = menu.getBoundingClientRect();
    const button = menu.closest('fieldset').querySelector('[aria-haspopup]').getBoundingClientRect();
    const field = menu.closest('fieldset').getBoundingClientRect();
    return popup.left === button.left && popup.right === button.right &&
      field.left === button.left && field.right === button.right &&
      popup.top >= 0 && popup.bottom <= innerHeight &&
      menu.contains(document.elementFromPoint(popup.left + 10, popup.bottom - 10));
  })).toBe(true);
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();
  await expect(dialog).toBeVisible();
  await expect(list).toBeHidden();
  await choose(dialog, 'Opus (Ogg)');
  const target = dialog.getByRole('button', { name: 'Target bitrate' });
  await target.tap();
  await expect(list.getByRole('option')).toHaveCount(15);
  await list.getByRole('option', { name: '256 kbps' }).tap();
  await expect(target).toHaveText('256 kbps');
  await expect(list).toBeHidden();
  await page.reload();
  await expect((await admin(page)).getByRole('button', { name: 'Target bitrate' })).toHaveText('256 kbps');
});

test('mixed Japanese and Latin track names use the bundled semibold faces', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1);
  writeFileSync(join(home, 'Music', 'しましまのバンビ Junior Sweet.wav'), wave());
  const fonts = [];
  page.on('response', response => {
    if (response.url().includes('/fonts/')) fonts.push(response.url());
  });
  await page.goto(url);
  const track = page.locator('.track').filter({ hasText: 'しましまのバンビ' });
  await track.click();
  for (const title of [track.locator('strong'), page.locator('#title')]) {
    await expect(title).toHaveCSS('font-weight', '600');
    await expect(title).toHaveCSS('font-family', /IBM Plex Sans JP/);
  }
  await page.evaluate(() => document.fonts.ready);
  expect(fonts.length).toBeGreaterThan(0);
  expect(fonts.length).toBeLessThan(120);
  expect(fonts.every(url => url.includes('600-normal'))).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('DOM.enable');
  await cdp.send('CSS.enable');
  const { root } = await cdp.send('DOM.getDocument');
  const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: root.nodeId, selector: '#title' });
  const result = await cdp.send('CSS.getPlatformFontsForNode', { nodeId });
  expect(result.fonts.filter(font => font.isCustomFont).map(font => font.familyName)).toEqual(
    expect.arrayContaining(['IBM Plex Sans', 'IBM Plex Sans JP SemiBold'])
  );
});

test('an unsupported original stops on the selected track until a manual action', async ({ page }) => {
  const { url } = await startLibrary('original', 2);
  await page.addInitScript(() => {
    const canPlay = HTMLMediaElement.prototype.canPlayType;
    HTMLMediaElement.prototype.canPlayType = function (mime) {
      return mime === 'audio/wav' ? '' : canPlay.call(this, mime);
    };
  });
  await page.goto(url);
  await page.locator('.track').first().click();
  await expect(page.getByRole('alert')).toHaveText('This browser does not support this format.');
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('video')).toHaveJSProperty('paused', true);
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect(page.getByRole('alert')).toBeVisible();
  const dialog = await admin(page);
  await choose(dialog, 'MP3');
  await dialog.getByRole('button', { name: 'Close admin' }).click();
  await expect(page.locator('video')).toHaveJSProperty('paused', true);
  await page.getByRole('button', { name: 'Play', exact: true }).click();
  await expect.poll(() => page.locator('video').evaluate(node => node.currentTime)).toBeGreaterThan(0);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('Admin refreshes unavailable DLNA addresses on a subscription update', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1, 6, 0.04, 2, 'dual');
  const { status } = await graphql(url, '{ status { dlnaEndpoints { device playlist } } }');
  expect(status.dlnaEndpoints).toHaveLength(2);
  let offline = true;
  await page.route('**/graphql', async route => {
    if (!offline || !route.request().postDataJSON().query.includes('query Status')) return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    json.data.status.dlnaEndpoints = [];
    await route.fulfill({ response, json });
  });
  await page.goto(url);
  await expect(page.locator('.track')).toHaveCount(1);
  const dialog = await admin(page);
  await expect(dialog.getByText('Unavailable', { exact: true })).toHaveCount(2);
  offline = false;
  writeFileSync(join(home, 'Music', 'Added.wav'), wave());
  await expect(dialog.locator('code')).toHaveText([
    ...status.dlnaEndpoints.map(endpoint => endpoint.device),
    ...status.dlnaEndpoints.map(endpoint => endpoint.playlist),
  ]);
});

test('reconnects the subscription and reloads the library after an offline change', async ({ page, context }) => {
  const { url, home } = await startLibrary('mp3', 1);
  const sockets = [];
  page.on('websocket', socket => sockets.push(socket));
  await page.addInitScript(() => {
    window.WebSocket = class extends WebSocket {
      constructor(...args) {
        super(...args);
        window.subscription = this;
      }
    };
  });
  await page.goto(url);
  await expect(page.locator('#count')).toHaveText('1 item');
  await expect.poll(() => sockets.length).toBe(1);
  await page.evaluate(() => window.subscription.close(4001, 'Test disconnect'));
  await expect.poll(() => sockets[0].isClosed()).toBe(true);
  await context.setOffline(true);
  writeFileSync(join(home, 'Music', 'New.wav'), wave());
  await context.setOffline(false);
  await expect.poll(() => sockets.length, { timeout: 12000 }).toBeGreaterThan(1);
  await expect(page.locator('.track')).toHaveCount(2);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('plays and receives catalog updates on an IPv6-only UI listener', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1, 6, 0.04, 2, 'ipv6');
  expect(new URL(url).hostname).toBe('[::1]');
  await page.goto(url);
  await expect(page.locator('.track')).toHaveCount(1);
  await page.locator('.track').click();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  writeFileSync(join(home, 'Music', 'Added.wav'), wave());
  await expect(page.locator('.track')).toHaveCount(2);
  const dialog = await admin(page);
  await expect(dialog.locator('#device code')).toContainText('http://[::1]:');
});
