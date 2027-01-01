import { expect, test } from '@playwright/test';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { startLibrary, stopLibraries, wave, graphql, operation } from './library.js';

const statusQuery = '{ status { dlnaEndpoints { device playlist } sessions { stalls } } }';

let root;
let base;

test.beforeAll(async () => {
  const library = await startLibrary('mp3', 12, 15);
  root = library.home;
  base = library.url;
});

test.afterAll(stopLibraries);

test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

async function expectPlayerGap(page, width) {
  await expect.poll(() => page.evaluate(() =>
    document.querySelector('footer').getBoundingClientRect().top - document.querySelector('#media-list').getBoundingClientRect().bottom
  )).toBe(width < 768 ? 16 : 20);
}

test('keeps the library and player usable at narrow and desktop widths', async ({ page }) => {
  await page.goto(base);
  await expect(page).toHaveTitle('hibari.rs');
  await expect(page.getByRole('tablist')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Admin', exact: true })).toBeVisible();
  await expect(page.locator('#admin')).toBeHidden();
  await expect(page.locator('#library #shuffle')).toHaveCount(0);
  await expect(page.locator('footer')).toBeVisible();
  await expect(page.locator('#format')).toBeHidden();
  await expect(page.getByRole('button', { name: 'Play' })).toBeDisabled();
  await page.locator('#search').focus();
  await expect(page.locator('#search')).toHaveAttribute('autocomplete', 'off');
  await expect(page.locator('#search')).toHaveCSS('outline-style', 'none');
  for (const field of ['#search', '#audio-only', '[aria-controls="library-options"]']) {
    await expect(page.locator(field)).toHaveCSS('border-width', '0px');
    await expect(page.locator(field)).not.toHaveCSS('box-shadow', 'none');
  }
  await expect(page.locator('.track')).toHaveCount(12);
  await expect(page.locator('#media-list #count')).toHaveText('12 items');
  await expect(page.getByRole('navigation', { name: 'Pagination' })).toHaveCount(0);
  await page.locator('.track').first().click();
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(element => element.currentTime)).toBeGreaterThan(0.3);
  await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible();
  await page.getByRole('button', { name: 'Pause' }).click();
  await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  const heading = page.getByRole('heading', { name: 'Library', exact: true });
  await page.setViewportSize({ width: 1280, height: 810 });
  const desktop = await heading.boundingBox();
  for (const width of [320, 390, 640, 664, 767, 768, 820, 1024, 1280]) {
    await page.setViewportSize({ width, height: 810 });
    await expectPlayerGap(page, width);
    if (width >= 640) {
      const title = await heading.boundingBox();
      expect([title.y, title.height]).toEqual([desktop.y, desktop.height]);
    }
    const metrics = await page.evaluate(() => {
      const admin = document.querySelector('[aria-controls="admin"]').getBoundingClientRect();
      const player = document.querySelector('footer');
      const controls = [...document.querySelectorAll('button, input, code')];
      const table = getComputedStyle(document.querySelector('#media-list'));
      const list = document.querySelector('#media-list').getBoundingClientRect();
      const search = document.querySelector('#search').getBoundingClientRect();
      const audio = document.querySelector('#audio-only').closest('label').getBoundingClientRect();
      const folders = document.querySelector('nav[aria-label="Folders"]').getBoundingClientRect();
      const gap = window.innerWidth >= 768 ? 20 : 16;
      const bar = player.getBoundingClientRect();
      const library = getComputedStyle(document.querySelector('#library'));
      const buttons = [...player.querySelectorAll('button')].filter(button => button.offsetWidth).map(button => button.getBoundingClientRect());
      const progress = player.querySelector('#seek').getBoundingClientRect();
      const mute = player.querySelector('[aria-label="Mute"]').getBoundingClientRect();
      const volume = player.querySelector('#volume').getBoundingClientRect();
      const eq = player.querySelector('[aria-label="EQ"]').getBoundingClientRect();
      const queue = player.querySelector('#queue').getBoundingClientRect();
      const badge = player.querySelector('#format');
      const format = badge.getBoundingClientRect();
      const title = player.querySelector('#title');
      const info = title.parentElement.parentElement.getBoundingClientRect();
      const subtitle = player.querySelector('#subtitle').getBoundingClientRect();
      return {
        width: document.documentElement.scrollWidth,
        clipped: player.scrollWidth > player.clientWidth,
        font: controls.every(node => getComputedStyle(node).fontFamily.includes('IBM Plex Sans')),
        small: [...document.querySelectorAll('button, input, code, time, strong, #count, .tree-row, .track span')].every(
          node => getComputedStyle(node).fontSize === '12px'),
        loaded: document.fonts.check('500 16px "IBM Plex Sans"'),
        admin: admin.right === list.right && admin.top < 30,
        aligned: search.left === list.left,
        gap: audio.left - search.right === gap && (window.innerWidth >= 768
          ? list.top - search.bottom === gap && list.left - folders.right === gap && admin.left - audio.right === gap
          : folders.top - search.bottom === gap && list.top - folders.bottom === gap),
        uniformRows: getComputedStyle(document.querySelector('.track[aria-current="true"]')).backgroundColor ===
          getComputedStyle(document.querySelector('.track[aria-current="false"]')).backgroundColor,
        fixed: getComputedStyle(player).position === 'fixed' && bar.left === 0 && bar.right === innerWidth && bar.bottom === innerHeight &&
          bar.height === (innerWidth < 768 ? 124 : 84) && getComputedStyle(player).borderRadius === '0px' &&
          getComputedStyle(player).boxShadow !== 'none',
        separated: bar.top - list.bottom === gap && (innerWidth < 768 || folders.bottom === list.bottom),
        spacing: buttons[0].top - bar.top >= 10 && bar.bottom - progress.bottom >= 10,
        rounded: table.borderRadius === '8px' && table.overflow === 'hidden',
        shadow: table.boxShadow !== 'none' && table.boxShadow.match(/rgba?\([^)]+\)/g).every(color => /^rgba?\(0, 0, 0[,)]/.test(color)),
        white: getComputedStyle(document.documentElement).backgroundColor === 'rgb(255, 255, 255)' &&
          getComputedStyle(document.body).backgroundImage === 'none',
        flat: library.borderRadius === '0px' && library.boxShadow === 'none',
        icons: getComputedStyle(document.querySelector('.track[aria-current="true"] svg').parentElement).backgroundColor ===
          getComputedStyle(document.querySelector('.track[aria-current="false"] svg').parentElement).backgroundColor &&
          getComputedStyle(document.querySelector('#player div span svg').parentElement).backgroundColor ===
          getComputedStyle(document.querySelector('.track[aria-current="false"] svg').parentElement).backgroundColor,
        buttons: buttons.length === 8 && eq.right < queue.left && eq.top === queue.top && buttons.every(button => button.width === 36 && button.height === 36),
        volume: mute.right < volume.left && volume.width >= 40 && volume.right < eq.left &&
          mute.top === eq.top && volume.top > mute.top && volume.bottom < mute.bottom &&
          document.elementFromPoint(volume.left + volume.width / 2, volume.top + volume.height / 2) === player.querySelector('#volume'),
        progress: progress.top >= buttons[0].bottom,
        format: format.left > Math.max(title.getBoundingClientRect().right, subtitle.right) &&
          format.right === info.right && format.top >= info.top && format.bottom <= info.bottom &&
          format.right < mute.left && badge.scrollWidth <= badge.clientWidth,
      };
    });
    expect(metrics).toEqual({ width, clipped: false, font: true, small: true, loaded: true, admin: true, aligned: true, gap: true, uniformRows: true, fixed: true, separated: true, spacing: true, rounded: true, shadow: true,
      white: true, flat: true, icons: true, buttons: true, volume: true, progress: true, format: true });
  }
  await expect(page.locator('#player')).not.toContainText('Buffered');
  const badge = page.locator('#format');
  await expect(badge).toHaveText('MP3');
  await expect(badge).toHaveCSS('border-radius', '8px');
  await expect(badge).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  const roots = await page.locator('#folders > [role="treeitem"] > .tree-row').evaluateAll(rows =>
    rows.map(row => [row.querySelector(':scope > svg').getBoundingClientRect().left - row.getBoundingClientRect().left,
      row.lastElementChild.getBoundingClientRect().left - row.getBoundingClientRect().left]));
  expect(roots).toHaveLength(3);
  expect(roots[0]).toEqual([12, 38]);
  expect(roots[1]).toEqual(roots[2]);
  const slider = page.getByRole('slider', { name: 'Playback position' });
  await expect(slider).toBeEnabled();
  await slider.press('Home');
  await expect.poll(() => media.evaluate(element => element.currentTime)).toBe(0);
  await slider.press('ArrowRight');
  await expect.poll(() => media.evaluate(element => element.currentTime)).toBeCloseTo(0.1, 2);
  await page.close();
});

test.describe('mouse input', () => {
  test.use({ hasTouch: false, viewport: { width: 1280, height: 820 } });

  test('the Admin button only gains a background on hover', async ({ page }) => {
    await page.goto(base);
    const open = page.getByRole('button', { name: 'Admin', exact: true });
    await expect(open).toHaveCSS('border-width', '0px');
    await expect(open).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    await open.hover();
    await expect(open).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    await page.mouse.move(0, 0);
    await expect(open).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  });
});

test('Admin opens above the library and dismisses without interrupting playback', async ({ page }) => {
  await page.goto(base);
  const open = page.getByRole('button', { name: 'Admin', exact: true });
  const dialog = page.getByRole('dialog', { name: 'Admin' });
  const close = dialog.getByRole('button', { name: 'Close admin' });
  await page.locator('#search').fill('Song 03');
  await page.locator('.track').click();
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0);
  const position = await media.evaluate(node => node.currentTime);
  await open.tap();
  await expect(dialog).toBeVisible();
  const { status } = await graphql(base, statusQuery);
  const content = dialog.locator('div.overflow-y-auto');
  await expect(content).toHaveCSS('scrollbar-width', 'none');
  await expect(page.locator('html')).toHaveCSS('scrollbar-width', 'none');
  await expect(page.locator('main')).toHaveCSS('scrollbar-width', 'none');
  await expect(dialog.locator('h3')).toHaveText(['Playback', 'Library', 'DLNA device URL', 'Playlist', 'Browser sessions', 'DLNA clients and renderers']);
  await expect(dialog.locator('code')).toHaveText([status.dlnaEndpoints[0].device, status.dlnaEndpoints[0].playlist]);
  await expect(dialog).not.toContainText(/LAN or subnet route|Web UI address/);
  await expect(dialog).not.toContainText(`${base}/library.m3u`);
  const layout = await dialog.evaluate(node => {
    const sections = [...node.querySelectorAll('section')];
    const backdrop = getComputedStyle(node, '::backdrop');
    return {
      blurred: backdrop.backdropFilter.includes('blur'),
      plain: sections.every(section => getComputedStyle(section).boxShadow === 'none' && section.querySelector('h3 svg')),
      stacked: sections.every((section, index) => !index || section.getBoundingClientRect().top >= sections[index - 1].getBoundingClientRect().bottom),
    };
  });
  expect(layout).toEqual({ blurred: true, plain: true, stacked: true });
  await page.setViewportSize({ width: 390, height: 520 });
  await content.evaluate(element => { element.scrollTop = element.scrollHeight; });
  expect(await content.evaluate(element => element.scrollTop)).toBeGreaterThan(0);
  await expect(dialog.locator('h3').last()).toBeInViewport();
  await dialog.locator('#device').tap();
  await expect(dialog).toBeVisible();
  await page.touchscreen.tap(4, 4);
  await expect(dialog).toBeHidden();
  await expect(open).toBeFocused();
  await page.setViewportSize({ width: 1280, height: 680 });
  await open.press('Enter');
  await expect(close).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await open.click();
  await close.click();
  await expect(dialog).toBeHidden();
  await expect(open).toBeFocused();
  await expect(page.locator('#search')).toHaveValue('Song 03');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
  await page.close();
});

for (const shuffle of [false, true]) {
  test(`reuses prepared prefixes for consecutive skips, shuffle=${shuffle}`, async ({ page }) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    const requests = [];
    page.on('request', req => {
      if (req.url().includes('/media/')) requests.push(req);
    });
    await page.goto(base);
    await expect(page.locator('html')).toHaveAttribute('lang','en');
    await expect(page.getByRole('searchbox', {name:'Search library'})).toBeVisible();
    await expect(page.locator('.track')).toHaveCount(12);
    await page.locator('#search').fill('Song 02');
    await expect(page.locator('.track')).toHaveCount(1);
    await page.locator('#search').fill('');
    await expect(page.locator('.track')).toHaveCount(12);
    const opened = page.waitForResponse(operation('mutation OpenQueue'));
    await page.locator('.track').first().click();
    let queue = (await (await opened).json()).data.openQueue;
    const toggle = page.getByRole('button', { name: 'Shuffle' });
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');
    if (shuffle) {
      const shuffled = page.waitForResponse(operation('mutation ConfigurePlayback'));
      await toggle.click();
      queue = (await (await shuffled).json()).data.configurePlayback;
      await expect(toggle).toHaveAttribute('aria-pressed', 'true');
    }
    await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
    const prefixes = () => requests.filter(req => new URL(req.url()).searchParams.get('queue') === queue.id);
    await expect.poll(() => prefixes().length).toBe(3);
    for (const prefix of prefixes()) {
      expect(prefix.headers().range).toBe('bytes=0-119999');
      const response = await prefix.response();
      expect(response.status()).toBe(206);
      expect(await response.finished()).toBeNull();
    }
    const first = await page.locator('#title').innerText();
    await page.getByRole('button', { name: 'Next track' }).click();
    await expect.poll(() => requests.some(req => req.url().endsWith('start=120000'))).toBe(true);
    await page.locator('#next').click();
    await expect.poll(() => requests.filter(req => req.url().endsWith('start=120000')).length).toBe(2);
    await expect(page.locator('#title')).not.toHaveText(first);
    if (!shuffle) await expect(page.locator('#title')).toHaveText('Song 03');
    await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
    await page.getByRole('button', { name: 'Admin', exact: true }).click();
    await expect(page.locator('#device')).toContainText('/device.xml');
    await expect(page.locator('#sessions')).toContainText('MiB');
    await expect(page.locator('#sessions')).toContainText(/Start \d+ ms · Last skip \d+ ms · Stalls 0/);
    await expect(page.locator('#admin')).not.toContainText(/Source reads|Delivered/);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await page.close();
    await expect.poll(async () => (await graphql(base, statusQuery)).status.sessions.length).toBe(0);
    expect(errors).toEqual([]);
  });
}

test('limits original prefixes and reports a stall only once', async ({ page }) => {
  const { url } = await startLibrary('original', 5, 20);
  await page.goto(url);
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller) await new Promise(resolve => navigator.serviceWorker.oncontrollerchange = resolve);
  });
  const lengths = [];
  page.on('request', req => {
    if (!req.url().includes('session=')) return;
    lengths.push(Number(req.headers().range.split('-')[1]) + 1);
  });
  await page.locator('.track').first().click();
  await expect.poll(() => lengths.length).toBe(3);
  const prefix = wave(20).length / 4;
  expect(lengths).toEqual([prefix, prefix, 1_200_000 - 2 * prefix]);
  const media = page.locator('video');
  await media.evaluate(node => {
    node.dispatchEvent(new Event('waiting'));
    node.dispatchEvent(new Event('waiting'));
  });
  await expect.poll(async () => {
    const { sessions } = (await graphql(url, statusQuery)).status;
    return Number(sessions[0]?.stalls);
  }).toBe(1);
  await media.evaluate(node => node.dispatchEvent(new Event('playing')));
  await page.getByRole('button', { name: 'Admin', exact: true }).click();
  await expect(page.locator('#sessions')).toContainText(/Stalls 1 \([1-9]\d* ms\)/);
  await page.close();
});

test('Admin distinguishes a missing source from an empty directory and shows recovery', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1);
  await page.goto(url);
  await page.locator('.track').click();
  await page.getByRole('button', { name: 'Admin', exact: true }).click();
  const source = page.locator('#sources');
  await expect(source).toContainText('Ready · 1 item');
  const music = join(home, 'Music');
  const offline = join(home, 'offline');
  renameSync(music, offline);
  await expect(source).toContainText('Unavailable · 0 items', { timeout: 10000 });
  await expect(page.locator('#sessions')).toHaveText('No active sessions');
  await expect(page.locator('.track')).toHaveCount(0);
  mkdirSync(music);
  await expect(source).toContainText('Ready · 0 items', { timeout: 10000 });
  writeFileSync(join(music, 'Restored.wav'), wave());
  await expect(source).toContainText('Ready · 1 item', { timeout: 10000 });
  await expect(page.locator('.track')).toContainText('Restored');
  await page.close();
});

test('seeks to the end of a native stream with an initially unknown length', async ({ page }) => {
  const { url } = await startLibrary('opus', 2, [2, 15]);
  await page.goto(url);
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller) await new Promise(resolve => navigator.serviceWorker.oncontrollerchange = resolve);
  });
  const prepared = page.waitForResponse(response => response.request().headers().range === 'bytes=0-159999', { timeout: 9000 });
  await page.locator('.track').first().click();
  const media = page.locator('video');
  await media.evaluate(node => { node.playbackRate = 0.25; });
  expect(await (await prepared).finished()).toBeNull();
  const next = page.context().waitForEvent('response', response =>
    response.url().endsWith('/opus?start=160000') || response.request().headers().range?.startsWith('bytes=160000-')
  );
  const stream = page.waitForResponse(response => response.url().endsWith('/opus') && response.fromServiceWorker());
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Song 02');
  expect((await next).ok()).toBe(true);
  const initial = await stream;
  expect(initial.status()).toBe(200);
  expect(initial.headers()['content-length']).toBeUndefined();
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0);
  await media.evaluate(node => { node.currentTime = 4; node.playbackRate = 3; });
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(4);
  await page.waitForFunction(() => Number.isFinite(document.querySelector('video').duration));
  const seek = page.waitForResponse(response => response.url().endsWith('/opus?seekable=true'));
  const before = await page.locator('#seek').evaluate(slider => {
    const node = document.querySelector('video');
    const { duration, paused } = node;
    const buffered = node.buffered.end(0);
    const seekable = node.seekable.end(0);
    slider.valueAsNumber = duration - 0.1;
    const target = slider.valueAsNumber;
    slider.dispatchEvent(new Event('input', { bubbles: true }));
    return { duration, paused, buffered, seekable, target };
  });
  expect(before.paused).toBe(false);
  expect(before.buffered).toBeGreaterThanOrEqual(before.duration);
  expect(before.seekable).toBe(0);
  const { target } = before;
  expect(target).toBeCloseTo(14.9, 1);
  const response = await seek;
  expect(response.status()).toBe(206);
  const size = Number(response.headers()['content-length']);
  expect(response.headers()['content-range']).toBe(`bytes 0-${size - 1}/${size}`);
  await expect.poll(() => media.evaluate(node => node.seekable.length && node.seekable.end(0))).toBeGreaterThan(target);
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThanOrEqual(target);
  await expect(media).toHaveJSProperty('ended', true);
  await expect(page.getByRole('button', { name: 'Play', exact: true })).toBeVisible();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await page.close();
});

function ensureVideo() {
  const path = join(root, 'Music', 'Silent.mp4');
  if (existsSync(path)) return;
  const clip = readFileSync('tests/fixtures/silent.mp4');
  writeFileSync(path, Buffer.concat([clip, Buffer.alloc(550000)]));
}

test('keeps the current video playing and advances to the next song with Music Only', async ({ page }) => {
  ensureVideo();
  writeFileSync(join(root,'Music','First.wav'),wave());
  await page.goto(base);
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller) await new Promise(resolve => navigator.serviceWorker.oncontrollerchange = resolve);
  });
  await expect(page.locator('.track')).toHaveCount(14);
  const clip = page.locator('.track').filter({ hasText: 'Silent test' });
  await expect(clip.locator('td').last()).toHaveText('MP4');
  await page.getByRole('button', { name: 'Title', exact: true }).click();
  await expect(page.locator('.track').first()).toContainText('First');
  await page.locator('.track').filter({ hasText: 'First' }).click();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await page.locator('#next').click();
  await expect(page.locator('video')).toBeVisible();
  await expect(page.locator('#format')).toHaveText('MP4');
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await page.locator('video').tap();
  await expect(page.getByRole('button', { name: 'Close video' })).toBeVisible();
  const media = page.locator('video');
  const src = await media.evaluate(node => node.currentSrc);
  await page.locator('#audio-only').check();
  await expect(clip).toHaveCount(0);
  await expect(page.locator('#count')).toHaveText('13 items');
  await expect(page.locator('#format')).toHaveText('MP4');
  await expect(media).toBeVisible();
  expect(await media.evaluate(node => node.currentSrc)).toBe(src);
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('#format')).toHaveText('MP3');
  await expect(page.locator('video')).toBeHidden();
  await expect(page.getByRole('button', { name: 'Close video' })).toBeHidden();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await page.close();
});

test('Music Only hides videos from search and skips them without restarting the current song', async ({ page }) => {
  ensureVideo();
  const first = join(root, 'Music', 'First.wav');
  if (!existsSync(first)) writeFileSync(first, wave());
  await page.goto(base);
  const audioOnly = page.getByRole('checkbox', { name: 'Music Only', exact: true });
  await expect(page.locator('label').filter({ has: audioOnly })).toHaveText('Music Only');
  const search = page.getByRole('searchbox', { name: 'Search library' });
  const tracks = page.locator('.track');
  await expect(tracks).toHaveCount(14);
  await search.fill('Silent test');
  await expect(tracks).toHaveCount(1);
  await audioOnly.check();
  await expect(tracks).toHaveCount(0);
  await expect(page.locator('#count')).toHaveText('0 items');
  await audioOnly.uncheck();
  await expect(tracks).toHaveCount(1);
  await search.fill('');
  await tracks.filter({ hasText: 'First' }).click();
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0.3);
  await page.getByRole('button', { name: 'Pause' }).click();
  const before = await media.evaluate(node => node.currentTime);
  await audioOnly.check();
  await expect(audioOnly).toBeEnabled();
  await expect(tracks).toHaveCount(13);
  await expect(page.locator('#title')).toHaveText('First');
  await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
  expect(await media.evaluate(node => node.currentTime)).toBe(before);
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(media).toBeHidden();
  await page.close();
});

test('a tap reveals the video close control and closing releases playback', async ({ page }) => {
  ensureVideo();
  await page.goto(base);
  await page.locator('#search').fill('Silent test');
  const track = page.locator('.track');
  const video = page.locator('video');
  const close = page.getByRole('button', { name: 'Close video' });
  await expect(track).toHaveCount(1);
  await expect(track).toContainText('Silent test');
  await track.click();
  await expect(video).toBeVisible();
  await expect.poll(() => video.evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await expect(close).toBeHidden();
  await video.tap();
  await expect(close).toBeVisible();
  await video.tap();
  await expect(close).toBeHidden();
  await video.tap();
  for (const [width, height] of [[320, 650], [390, 844], [844, 390], [1280, 900]]) {
    await page.setViewportSize({ width, height });
    await expectPlayerGap(page, width);
    const bounds = await page.evaluate(() => {
      const rect = selector => document.querySelector(selector).getBoundingClientRect();
      const player = rect('footer');
      const video = rect('video');
      const close = rect('[aria-label="Close video"]');
      return {
        fits: player.height <= innerHeight * 2 / 3 + 1 && player.bottom === innerHeight,
        flush: player.top === video.top && player.width === video.width,
        gap: rect('#play').top - video.bottom >= 16,
        corner: close.top - video.top < 12 && video.right - close.right < 12,
        separated: rect('#media-list').bottom <= player.top && rect('main').bottom === player.top &&
          (innerWidth < 768 || rect('nav[aria-label="Folders"]').bottom === rect('#media-list').bottom) &&
          document.elementFromPoint(innerWidth / 2, video.top + 5) === document.querySelector('video') &&
          document.documentElement.scrollHeight <= innerHeight,
      };
    });
    expect(bounds).toEqual({ fits: true, flush: true, gap: true, corner: true, separated: true });
    if (width < 768) {
      const trigger = page.locator('[aria-controls="library-options"]');
      await trigger.tap();
      const menu = await page.locator('#library-options').boundingBox();
      expect(menu.y + menu.height).toBeLessThanOrEqual((await page.locator('footer').boundingBox()).y);
      await trigger.tap();
    }
  }
  await close.tap();
  await expect(video).toBeHidden();
  await expect.poll(() => page.locator('#media-list').evaluate(list => list.getBoundingClientRect().bottom)).toBe(900 - 84 - 20);
  await expect(page.getByRole('button', { name: 'Play' })).toBeDisabled();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect.poll(async () => (await graphql(base, statusQuery)).status.sessions.length).toBe(0);
  await track.click();
  await expect(video).toBeVisible();
  await expect(close).toBeHidden();
  await page.close();
});

test('keeps the library visible and ignores a second selection while the queue is opening', async ({ page }) => {
  const { url } = await startLibrary('mp3', 5, 10);
  await page.goto(url);
  const rows = page.locator('.track');
  await rows.first().tap();
  await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  const list = page.locator('#media-list');
  const controls = page.locator('#audio-only, #play, #next');
  const original = await controls.evaluateAll(nodes => nodes.map(node => getComputedStyle(node).opacity));
  let opens = 0;
  let release;
  const waiting = new Promise(resolve => { release = resolve; });
  await page.route('**/graphql', async route => {
    if (route.request().postDataJSON().query.includes('mutation OpenQueue')) {
      opens++;
      await waiting;
    }
    await route.continue();
  });
  try {
    await rows.nth(1).tap();
    await expect(list).toHaveAttribute('aria-busy', 'true');
    await expect(page.locator('#play')).toBeDisabled();
    await expect(page.locator('#audio-only')).toBeDisabled();
    expect(await controls.evaluateAll(nodes => nodes.map(node => getComputedStyle(node).opacity))).toEqual(original);
    expect(await rows.evaluateAll(nodes => nodes.map(row => getComputedStyle(row).opacity))).toEqual(Array(5).fill('1'));
    await rows.nth(3).locator('button').press('Enter');
    await expect(page.locator('#title')).toHaveText('Song 01');
  } finally {
    release();
  }
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect(list).toHaveAttribute('aria-busy', 'false');
  await page.locator('#next').tap();
  await expect(page.locator('#title')).toHaveText('Song 03');
  await expect(rows.nth(2)).toHaveAttribute('aria-current', 'true');
  await expect(rows.nth(1)).toHaveAttribute('aria-current', 'false');
  expect(opens).toBe(1);
});

test('changing shuffle keeps the paused track and restores the original order', async ({ page }) => {
  await page.goto(base);
  await page.locator('.track').filter({ hasText: 'Song 05' }).click();
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(element => element.currentTime)).toBeGreaterThan(0.3);
  await page.getByRole('button', { name: 'Pause' }).click();
  const position = await media.evaluate(element => element.currentTime);
  await page.locator('#search').fill('Song 08');
  const shuffle = page.getByRole('button', { name: 'Shuffle' });
  for (const enabled of ['true', 'false']) {
    await shuffle.click();
    await expect(shuffle).toHaveAttribute('aria-pressed', enabled);
    await expect(page.locator('#title')).toHaveText('Song 05');
    await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
    expect(await media.evaluate(element => element.currentTime)).toBe(position);
  }
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Song 06');
  await page.close();
});

test('the last track and an expired session stop without a warning', async ({ page }) => {
  await page.goto(base);
  await page.locator('#search').fill('Song 01');
  const opened = page.waitForResponse(operation('mutation OpenQueue'));
  await page.locator('.track').click();
  const response = await opened;
  const { session } = response.request().postDataJSON().variables.input;
  const { id } = (await response.json()).data.openQueue;
  const media = page.locator('video');
  await expect.poll(() => media.evaluate(element => Number.isFinite(element.duration) && element.currentTime > 0)).toBe(true);
  await media.evaluate(element => { element.currentTime = element.duration - 0.1; });
  await expect(media).toHaveJSProperty('ended', true);
  await expect(page.getByRole('button', { name: 'Play' })).toBeEnabled();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await graphql(base, 'mutation($session:ID!,$queue:ID!) { closeSession(session:$session,queue:$queue) }', { session, queue: id });
  await page.getByRole('button', { name: 'Play' }).click();
  await expect(page.getByRole('button', { name: 'Play' })).toBeDisabled();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.close();
});

test('repeat all wraps the queue and repeat one replays only on natural completion', async ({ page }) => {
  await page.goto(base);
  await page.locator('#search').fill('Song');
  await page.locator('.track').filter({ hasText: 'Song 12' }).click();
  const next = page.getByRole('button', { name: 'Next track' });
  await expect(next).toBeDisabled();
  const media = page.locator('video');
  const finish = async () => {
    await expect.poll(() => media.evaluate(element => Number.isFinite(element.duration) && element.currentTime > 0)).toBe(true);
    await media.evaluate(element => { element.currentTime = element.duration - 0.1; });
  };
  await page.getByRole('button', { name: 'Repeat off' }).click();
  await expect(page.getByRole('button', { name: 'Repeat one' })).toHaveAttribute('aria-pressed', 'true');
  await expect(next).toBeDisabled();
  await finish();
  await expect.poll(() => media.evaluate(element => element.currentTime)).toBeLessThan(1);
  await expect(page.locator('#title')).toHaveText('Song 12');
  await page.getByRole('button', { name: 'Repeat one' }).click();
  await expect(page.getByRole('button', { name: 'Repeat all' })).toHaveAttribute('aria-pressed', 'true');
  await expect(next).toBeEnabled();
  await next.click();
  await expect(page.locator('#title')).toHaveText('Song 01');
  await page.getByRole('button', { name: 'Previous track' }).click();
  await expect(page.locator('#title')).toHaveText('Song 12');
  await finish();
  await expect(page.locator('#title')).toHaveText('Song 01');
  await page.getByRole('button', { name: 'Repeat all' }).click();
  await expect(page.getByRole('button', { name: 'Repeat off' })).toHaveAttribute('aria-pressed', 'false');
  await next.click();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await page.close();
});

test('the folder tree works with touch and keyboard and shows embedded art', async ({ page }) => {
  const folder = join(root, 'Music', 'Albums');
  mkdirSync(folder);
  writeFileSync(join(folder, 'Artwork.flac'), readFileSync('tests/fixtures/cover.flac'));
  await page.goto(base);
  const select = page.getByRole('navigation', { name: 'Folders' }).getByRole('button');
  await expect(page.locator('.track').filter({ hasText: 'Artwork' })).toBeVisible();
  const total = await page.locator('.track').count();
  const table = page.locator('#media-list');
  const initial = await table.boundingBox();
  await select.tap();
  await expect(page.getByRole('tree')).toBeVisible();
  await expect(page.getByRole('treeitem', { name: 'Music', exact: true })).toBeVisible();
  await expect(page.locator('#library-options')).not.toHaveCSS('box-shadow', 'none');
  expect(await table.boundingBox()).toEqual(initial);
  const popup = await page.locator('#library-options').boundingBox();
  expect(popup.y).toBeLessThan(initial.y);
  expect(popup.y + popup.height).toBeGreaterThan(initial.y);
  for (const width of [664, 390, 320]) {
    await page.setViewportSize({ width, height: 810 });
    const edges = await page.evaluate(() => {
      const popupElement = document.querySelector('#library-options');
      const popup = popupElement.getBoundingClientRect();
      const toggle = popupElement.querySelector('[role="radiogroup"]').getBoundingClientRect();
      const table = document.querySelector('#media-list').getBoundingClientRect();
      const first = document.querySelector('#folders .tree-row').getBoundingClientRect();
      const last = document.querySelector('#folders > [role="treeitem"]:last-child .tree-row').getBoundingClientRect();
      return {
        popup: [popup.left, popup.right],
        table: [table.left, table.right],
        padding: [first.top - toggle.bottom, popup.right - first.right, popup.bottom - last.bottom, first.left - popup.left],
      };
    });
    expect(edges.popup).toEqual(edges.table);
    expect(edges.padding).toEqual([8, 8, 8, 8]);
  }
  await page.locator('#search').tap();
  await expect(page.getByRole('tree')).toBeHidden();
  await select.tap();
  await page.getByRole('treeitem', { name: 'Music', exact: true }).tap();
  await select.tap();
  await page.getByRole('treeitem', { name: 'Albums' }).tap();
  await expect(page.locator('.track')).toHaveCount(1);
  await page.locator('.track').click();
  await expect(page.locator('#format')).toHaveText('MP3');
  for (const selector of ['.track img', '#player img']) {
    await expect(page.locator(selector)).toHaveJSProperty('naturalWidth', 96);
  }
  await select.press('Enter');
  const albums = page.getByRole('treeitem', { name: 'Albums' });
  await albums.press('Home');
  await page.keyboard.press('Enter');
  await expect(page.locator('.track')).toHaveCount(total);
  await select.press('Enter');
  await page.getByRole('treeitem', { name: 'All Media' }).press('ArrowDown');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('tree')).toBeHidden();
  await expect(select).toBeFocused();
  await page.close();
});

test('browses artists across folders and queues only the filtered selection', async ({ page }) => {
  const { home, url } = await startLibrary('mp3', 1);
  const audio = readFileSync('tests/fixtures/silent.m4a');
  writeFileSync(join(home, 'Music', 'Track.m4a'), audio);
  writeFileSync(join(home, 'Movies', 'Clip.mp4'), readFileSync('tests/fixtures/silent.mp4'));
  audio.write('Young Band', audio.indexOf('CraftGuild'));
  writeFileSync(join(home, 'Music', 'Other.m4a'), audio);
  await page.goto(url);
  const tracks = page.locator('.track');
  await expect(tracks).toHaveCount(4);
  const trigger = page.locator('[aria-controls="library-options"]');
  const toggle = page.getByRole('radiogroup', { name: 'Browse by' });
  const folders = toggle.getByRole('radio', { name: 'Folders' });
  const artists = toggle.getByRole('radio', { name: 'Artists' });
  const tree = page.getByRole('tree');
  await trigger.tap();
  await tree.getByRole('treeitem', { name: 'Music', exact: true }).tap();
  await expect(tracks).toHaveCount(3);
  await trigger.tap();
  await expect(folders).toBeChecked();
  await artists.tap();
  await expect(artists).toBeChecked();
  await artists.tap();
  await expect(artists).toBeChecked();
  await expect(tree.getByRole('treeitem')).toHaveText(['All Media', 'CraftGuild', 'Unknown Artist', 'Young Band']);
  await tree.getByRole('treeitem', { name: 'CraftGuild' }).tap();
  await expect(trigger).toHaveText('CraftGuild');
  await expect(tracks).toHaveCount(2);
  await page.locator('#search').fill('Tests');
  await expect(tracks).toHaveCount(2);
  await page.locator('#audio-only').check();
  await expect(tracks).toHaveCount(1);
  const opened = page.waitForResponse(operation('mutation OpenQueue'));
  await tracks.click();
  const queue = (await (await opened).json()).data.openQueue;
  expect(queue.count).toBe(1);
  expect(queue.current.item.artist).toEqual('CraftGuild');
  await page.setViewportSize({ width: 1024, height: 720 });
  await artists.press('ArrowLeft');
  await expect(folders).toBeChecked();
  await expect(folders).toBeFocused();
  await expect(tree.getByRole('treeitem', { name: 'Music' })).toHaveAttribute('aria-selected', 'true');
  await expect(tracks).toHaveCount(2);
  await folders.press('ArrowRight');
  await expect(artists).toBeChecked();
  await expect(tree.getByRole('treeitem', { name: 'CraftGuild' })).toHaveAttribute('aria-selected', 'true');
  await expect(tracks).toHaveCount(1);
  await page.locator('#search').fill('');
  await tree.getByRole('treeitem', { name: 'CraftGuild' }).press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(tracks).toHaveText(/Song 01/);
  await expect(page.locator('#title')).toHaveText('Silent test');
  await page.close();
});

test('keeps five aligned columns and scrolls only the media table', async ({ page }) => {
  const { home, url } = await startLibrary('mp3', 1);
  const longTitle = '長い日本語の曲名'.repeat(6);
  writeFileSync(join(home, 'Music', longTitle + '.wav'), wave());
  writeFileSync(join(home, 'Movies', 'Clip.mp4'), readFileSync('tests/fixtures/silent.mp4'));
  await page.goto(url);
  const table = page.getByRole('table', { name: 'Media' });
  await expect(table.locator('.track')).toHaveCount(3);
  await expect(table.getByRole('columnheader')).toHaveText(['Title', 'Album', 'Artist', 'Duration', 'Format']);
  await expect(table.locator('th button')).toHaveCount(4);
  await expect(table.locator('th[aria-sort]')).toHaveCount(0);
  await expect(table.locator('.track').first()).toContainText('Silent test');
  const heading = table.getByRole('columnheader', { name: 'Title' });
  await heading.getByRole('button').click();
  await expect(heading).toHaveAttribute('aria-sort', 'ascending');
  await heading.getByRole('button').click();
  await expect(heading).toHaveAttribute('aria-sort', 'descending');
  await expect(table.locator('.track').first()).toContainText(longTitle);
  await heading.getByRole('button').click();
  await expect(table.locator('th[aria-sort]')).toHaveCount(0);
  await expect(table.locator('.track').first()).toContainText('Silent test');
  const video = table.locator('.track').filter({ hasText: 'Silent test' });
  await expect(video.locator('td')).toHaveText(['Silent test', 'Tests', 'CraftGuild', '0:01', 'MP4']);
  const title = table.getByRole('button', { name: longTitle });
  await expect(title.locator('strong')).toHaveAttribute('title', longTitle);
  await expect(title.locator('strong')).toHaveCSS('text-overflow', 'ellipsis');
  await expect(title.locator('strong')).toHaveCSS('white-space', 'nowrap');
  const scroll = page.locator('#media-list > div:has(#tracks)');
  for (const width of [320, 390, 768, 1024, 1280]) {
    await page.setViewportSize({ width, height: 810 });
    const layout = await scroll.evaluate(list => {
      list.scrollLeft = 0;
      const rects = selector => [...list.querySelectorAll(selector)].map(node => {
        const { x, width } = node.getBoundingClientRect();
        return [x, width];
      });
      const header = rects('th');
      const cells = rects('tbody tr:first-child td');
      const text = list.querySelector('tbody tr:last-child strong');
      const footer = list.nextElementSibling.getBoundingClientRect().left;
      list.scrollLeft = list.scrollWidth;
      return {
        aligned: JSON.stringify(header) === JSON.stringify(cells),
        clipped: text.scrollWidth > text.clientWidth,
        overflow: list.scrollLeft > 0,
        moved: rects('th')[0][0] < header[0][0],
        footer: list.nextElementSibling.getBoundingClientRect().left === footer,
        pageWidth: document.documentElement.scrollWidth,
      };
    });
    const overflow = width < 1024;
    expect(layout).toEqual({ aligned: true, clipped: true, overflow, moved: overflow, footer: true, pageWidth: width });
  }
  await page.setViewportSize({ width: 320, height: 810 });
  await scroll.evaluate(list => { list.scrollLeft = list.scrollWidth; });
  await table.locator('.track').last().locator('td').last().tap();
  await expect(page.locator('#title')).toHaveText(longTitle);
  await expect(table.locator('.track').last().locator('td').last()).toHaveText('WAV');
  const badge = table.locator('.track').last().locator('td:last-child span');
  await expect(badge).toHaveCSS('border-radius', '8px');
  await expect(page.locator('#format')).toHaveText('MP3');
  await expect(page.locator('#title')).toHaveCSS('text-overflow', 'ellipsis');
  const playerTitle = await page.locator('#title').boundingBox();
  const playerBadge = await page.locator('#format').boundingBox();
  expect(playerTitle.width).toBeGreaterThan(0);
  expect(playerTitle.x + playerTitle.width).toBeLessThan(playerBadge.x);
  await table.getByRole('button', { name: 'Song 01' }).press('Enter');
  await expect(page.locator('#title')).toHaveText('Song 01');
});

test('saves sorting per browser and applies it to the queue on the next selection', async ({ page, context }) => {
  const { url } = await startLibrary('mp3', 3, [6, 10, 8]);
  await page.goto(url);
  const rows = page.locator('.track');
  const titles = rows.locator('strong');
  await expect(titles).toHaveText(['Song 01', 'Song 02', 'Song 03']);
  await rows.first().tap();
  await expect(page.locator('#title')).toHaveText('Song 01');
  const heading = name => page.getByRole('columnheader', { name });
  for (const name of ['Album', 'Artist', 'Duration']) {
    await heading(name).getByRole('button').press('Enter');
    await expect(heading(name)).toHaveAttribute('aria-sort', 'ascending');
  }
  await expect(titles).toHaveText(['Song 01', 'Song 03', 'Song 02']);
  await heading('Duration').getByRole('button').tap();
  await expect(heading('Duration')).toHaveAttribute('aria-sort', 'descending');
  await expect(titles).toHaveText(['Song 02', 'Song 03', 'Song 01']);
  await page.locator('#next').tap();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await rows.first().tap();
  await expect(page.locator('#prev')).toBeDisabled();
  await page.locator('#next').tap();
  await expect(page.locator('#title')).toHaveText('Song 03');
  await page.locator('#search').fill('Song 0');
  await expect(titles).toHaveText(['Song 02', 'Song 03', 'Song 01']);
  const other = await context.newPage();
  await other.goto(url);
  await expect(other.locator('.track strong')).toHaveText(['Song 02', 'Song 03', 'Song 01']);
  await other.close();
  await page.reload();
  await expect(titles).toHaveText(['Song 02', 'Song 03', 'Song 01']);
  await heading('Duration').getByRole('button').tap();
  await expect(page.locator('th[aria-sort]')).toHaveCount(0);
  await expect(titles).toHaveText(['Song 01', 'Song 02', 'Song 03']);
  await page.evaluate(() => localStorage.setItem('hibari.library.sort', '{"key":"DURATION","direction":"DESC"}'));
  await page.reload();
  await expect(titles).toHaveText(['Song 01', 'Song 02', 'Song 03']);
  await expect(page.locator('th[aria-sort]')).toHaveCount(0);
});

test('filters each source separately and plays across page boundaries', async ({ page }) => {
  const music = join(root, 'Music', 'Archive', 'Live');
  const movies = join(root, 'Movies', 'Archive', 'Live');
  mkdirSync(music, { recursive: true });
  mkdirSync(movies, { recursive: true });
  const bytes = wave();
  for (let i = 1; i <= 51; i++) {
    writeFileSync(join(music, `Set ${String(i).padStart(2, '0')}.wav`), bytes);
  }
  writeFileSync(join(movies, 'Clip.mp4'), readFileSync('tests/fixtures/silent.mp4'));
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.goto(base);
  const tree = page.getByRole('tree');
  const musicRoot = tree.getByRole('treeitem', { name: 'Music', exact: true });
  const movieRoot = tree.getByRole('treeitem', { name: 'Movies', exact: true });
  await expect(movieRoot).toHaveAttribute('aria-expanded', 'false');
  await movieRoot.click();
  await expect(page.locator('.track')).toHaveCount(1);
  await expect(page.locator('.track')).toContainText('Silent test');
  await expect(page.locator('#media-list #count')).toHaveText('1 item');
  await page.locator('#audio-only').check();
  await expect(page.locator('.track')).toHaveCount(0);
  await expect(page.locator('#media-list #count')).toHaveText('0 items');
  await page.locator('#audio-only').uncheck();
  await musicRoot.click();
  await musicRoot.getByRole('treeitem', { name: 'Archive', exact: true }).click();
  const count = page.locator('#media-list #count');
  await expect(count).toHaveText('51 items');
  await expect(page.getByText('1 - 50 of 51 items', { exact: true })).toBeVisible();
  await expect(page.locator('.track')).toHaveCount(50);
  const pagination = page.getByRole('navigation', { name: 'Pagination' });
  await page.locator('.track button').first().focus();
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press('Tab');
    const row = await page.locator('.track:focus-within').boundingBox();
    expect(row.y + row.height).toBeLessThanOrEqual((await pagination.boundingBox()).y);
  }
  const scroll = page.locator('#media-list > div:has(#tracks)');
  await scroll.evaluate(list => { list.scrollTop = list.scrollHeight; });
  const last = await page.locator('.track').last().boundingBox();
  const pager = await pagination.boundingBox();
  const summary = await count.boundingBox();
  expect(summary.x + summary.width).toBeLessThan(pager.x);
  expect(Math.abs(summary.y + summary.height / 2 - (pager.y + pager.height / 2))).toBeLessThanOrEqual(1);
  expect(last.y + last.height).toBeLessThanOrEqual(pager.y);
  expect(pager.y + pager.height).toBeLessThanOrEqual((await page.locator('footer').boundingBox()).y);
  await page.locator('.track').last().click();
  await expect(page.locator('#title')).toHaveText('Set 50');
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Set 51');
  await page.getByRole('button', { name: 'Next page' }).click();
  await expect(page.locator('.track')).toHaveCount(1);
  await expect(page.locator('.track')).toHaveAttribute('aria-current', 'true');
  await expect(page.getByText('51 - 51 of 51 items', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Title', exact: true }).click();
  await expect(page.locator('.track strong').first()).toHaveText('Set 01');
  await page.getByRole('button', { name: 'Title', exact: true }).click();
  await expect(page.locator('.track strong').first()).toHaveText('Set 51');
  await expect(page.locator('.track')).toHaveCount(50);
  await page.getByRole('button', { name: 'Title', exact: true }).click();
  await expect(page.locator('.track strong').first()).toHaveText('Set 01');
  await page.getByRole('button', { name: 'Next page' }).click();
  await expect(page.locator('.track')).toHaveCount(1);
  await page.setViewportSize({ width: 320, height: 650 });
  await expect(count).toHaveText('51 items');
  await expect(pagination.getByText('Page 2 of 2')).toBeVisible();
  await pagination.getByRole('button', { name: 'Previous page' }).tap();
  await expect(pagination.getByText('Page 1 of 2')).toBeVisible();
  await expect(count).toHaveText('51 items');
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.locator('#search').fill('Set 01');
  await expect(count).toHaveText('1 item');
  await expect(page.locator('.track')).toHaveText(/Set 01/);
  await expect(pagination).toHaveCount(0);
  await page.locator('#search').fill('');
  await expect(page.locator('.track')).toHaveCount(50);
  await page.getByRole('button', { name: 'Page 2' }).click();
  await page.locator('#audio-only').check();
  await expect(page.locator('.track')).toHaveCount(50);
  await page.getByRole('button', { name: 'Page 2' }).click();
  await musicRoot.getByRole('treeitem', { name: 'Live', exact: true }).click();
  await expect(page.locator('.track')).toHaveCount(50);
  await page.close();
});
