import { expect, test } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { startLibrary, stopLibraries, operation, graphql, wave } from './library.js';

test.afterAll(stopLibraries);
test.use({ viewport: { width: 320, height: 640 }, hasTouch: true });

async function setFade(page, seconds) {
  await page.getByRole('button', { name: 'Admin', exact: true }).tap();
  const slider = page.getByRole('slider', { name: 'Crossfade' });
  await slider.scrollIntoViewIfNeeded();
  const { width, height } = await slider.boundingBox();
  await slider.tap({ position: { x: 7 + (width - 14) * seconds / 15, y: height / 2 } });
  await expect(slider).toHaveValue(String(seconds));
  await page.getByRole('button', { name: 'Close admin' }).tap();
}

async function play(page, index = 0) {
  await page.locator('.track').nth(index).tap();
  await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(0);
}

async function openWithWorker(page, url, count) {
  await page.goto(url);
  await expect(page.locator('.track')).toHaveCount(count);
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller) await new Promise(resolve => navigator.serviceWorker.oncontrollerchange = resolve);
  });
}

async function seekToTail(page, seconds) {
  const media = page.locator('#media');
  await expect.poll(() => media.evaluate(node => Number.isFinite(node.duration))).toBe(true);
  await media.evaluate((node, remaining) => { node.currentTime = node.duration - remaining; }, seconds);
}

async function observeMix(page) {
  await page.addInitScript(() => {
    const connect = AudioNode.prototype.connect;
    window.channels = new Map();
    AudioNode.prototype.connect = function (destination, ...args) {
      if (this instanceof MediaElementAudioSourceNode && destination instanceof GainNode) {
        window.channels.set(this.mediaElement, destination);
      }
      return connect.call(this, destination, ...args);
    };
  });
}

function levels(page) {
  return page.evaluate(() => Array.from(window.channels, ([media, channel]) => ({
    current: media.id === 'media', paused: media.paused, time: media.currentTime, gain: channel.gain.value,
  })));
}

test('prioritizes the next original within the 8 MiB limit and restores the ordinary limit when off', async ({ page }) => {
  const { url, home } = await startLibrary('original', 1, 30, 0.04, 16);
  const data = Buffer.concat([wave(1), Buffer.alloc(96000 * 119)]);
  data.writeUInt32LE(data.length - 8, 4);
  data.writeUInt32LE(384000, 24);
  data.writeUInt32LE(768000, 28);
  data.writeUInt32LE(data.length - 44, 40);
  writeFileSync(join(home, 'Music', 'Song 02.wav'), data);
  await openWithWorker(page, url, 2);
  await setFade(page, 15);
  const ranges = [];
  page.on('request', req => {
    if (req.url().includes('session=')) ranges.push(req.headers().range);
  });
  await play(page);
  await expect.poll(() => ranges).toEqual(['bytes=0-8388607']);
  await setFade(page, 0);
  await expect.poll(() => ranges).toEqual(['bytes=0-8388607', 'bytes=0-1199999']);
});

test('the slider is tab-local and persists across reloads', async ({ page, context }) => {
  const { url } = await startLibrary('mp3', 1);
  const other = await context.newPage();
  await other.goto(url);
  await other.locator('.track').waitFor();
  await page.goto(url);
  await page.locator('.track').waitFor();
  await setFade(page, 15);
  await other.getByRole('button', { name: 'Admin', exact: true }).click();
  await expect(other.getByRole('slider', { name: 'Crossfade' })).toHaveAttribute('aria-valuetext', 'Off');
  await page.reload();
  await page.getByRole('button', { name: 'Admin', exact: true }).tap();
  await expect(page.getByRole('slider', { name: 'Crossfade' })).toHaveAttribute('aria-valuetext', '15 seconds');
  await expect(page.locator('output[for="crossfade"]')).toHaveText('15 seconds');
});

test('Crossfade snaps to whole seconds and commits the preview on release', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.goto(url);
  await page.locator('.track').waitFor();
  await page.getByRole('button', { name: 'Admin', exact: true }).tap();
  const slider = page.getByRole('slider', { name: 'Crossfade' });
  const output = page.locator('output[for="crossfade"]');
  await expect(slider).toHaveAttribute('min', '0');
  await expect(slider).toHaveAttribute('max', '15');
  await expect(slider).toHaveAttribute('step', '1');
  await expect(slider).toHaveValue('0');
  await expect(output).toHaveText('Off');
  await slider.press('ArrowRight');
  await expect(slider).toBeFocused();
  await expect(slider).toHaveCSS('outline-style', 'none');
  await expect(output).toHaveText('1 second');
  await slider.press('End');
  await expect(output).toHaveText('15 seconds');
  await slider.scrollIntoViewIfNeeded();
  const { x, y, width, height } = await slider.boundingBox();
  await page.mouse.move(x + width - 7, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + 7 + (width - 14) * 8 / 15, y + height / 2, { steps: 5 });
  await expect(output).toHaveText('8 seconds');
  const saved = () => page.evaluate(() => localStorage.getItem('hibari.crossfade'));
  expect(await saved()).toBe('15');
  await page.mouse.up();
  expect(await saved()).toBe('8');
  await slider.press('Home');
  await expect(output).toHaveText('Off');
  await expect(slider).toHaveAttribute('aria-valuetext', 'Off');
  expect(await saved()).toBe('0');
});

for (const profile of ['mp3', 'opus', 'original']) {
  test(`overlaps ${profile} once, freezes both gains on pause, then releases the old source`, async ({ page }) => {
    const { url } = await startLibrary(profile, 3, 10);
    await observeMix(page);
    await page.goto(url);
    await setFade(page, 3);
    await play(page);
    if (profile !== 'opus') await seekToTail(page, 3.15);
    await expect(page.locator('#title')).toHaveText('Song 02', { timeout: 10000 });
    await expect.poll(async () => (await levels(page)).map(c => c.gain).every(g => g > 0.1 && g < 0.9)).toBe(true);
    const [outgoing, incoming] = await levels(page);
    expect(outgoing.current).toBe(false);
    expect(incoming.current).toBe(true);
    expect(outgoing.paused || incoming.paused).toBe(false);
    expect(outgoing.gain + incoming.gain).toBeCloseTo(1, 2);
    expect(incoming.time).toBeLessThan(1.5);
    await page.locator('#play').tap();
    await expect.poll(async () => (await levels(page)).every(c => c.paused)).toBe(true);
    const paused = await levels(page);
    await page.waitForTimeout(250);
    for (const [index, channel] of (await levels(page)).entries()) {
      expect(channel.time).toBeCloseTo(paused[index].time, 2);
      expect(channel.gain).toBeCloseTo(paused[index].gain, 2);
    }
    await page.locator('#play').tap();
    await expect.poll(async () => (await levels(page))[1].gain).toBeGreaterThan(paused[1].gain);
    await expect.poll(async () => (await levels(page))[0].gain).toBe(0);
    expect((await levels(page))[1].gain).toBe(1);
    await expect(page.locator('#title')).toHaveText('Song 02');
    await expect(page.locator('video')).toHaveJSProperty('src', '');
    await expect(page.locator('video')).toHaveJSProperty('paused', true);
    const { status } = await graphql(url, '{ status { sessions { index state } } }');
    expect(status.sessions).toEqual([{ index: 1, state: 'PLAYING' }]);
    await page.locator('#next').tap();
    await expect(page.locator('#title')).toHaveText('Song 03');
    await expect(page.locator('audio')).toHaveJSProperty('src', '');
  });
}

test('seek and Off cancel a fade, and a manual skip does not start one', async ({ page }) => {
  const { url } = await startLibrary('mp3', 3, 12);
  await page.goto(url);
  await setFade(page, 5);
  await play(page);
  await seekToTail(page, 4);
  await expect(page.locator('#title')).toHaveText('Song 02');
  await page.locator('#seek').press('PageUp');
  await expect(page.locator('video')).toHaveJSProperty('src', '');
  await expect(page.locator('#title')).toHaveText('Song 02');
  await seekToTail(page, 2);
  await expect(page.locator('#title')).toHaveText('Song 03');
  await setFade(page, 0);
  await expect(page.locator('audio')).toHaveJSProperty('src', '');
  await page.locator('#prev').tap();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect(page.locator('audio')).toHaveJSProperty('src', '');
});

test('shuffle uses the server neighbor and repeat all wraps the queue', async ({ page }) => {
  const { url } = await startLibrary('mp3', 3, 10);
  await page.goto(url);
  await setFade(page, 3);
  await play(page);
  const shuffle = page.waitForResponse(operation('mutation ConfigurePlayback'));
  await page.locator('#shuffle').tap();
  const { data } = await (await shuffle).json();
  await seekToTail(page, 2.8);
  await expect(page.locator('#title')).toHaveText(data.configurePlayback.next.item.title);
  await expect(page.locator('video')).toHaveJSProperty('paused', false);
  await page.locator('#shuffle').tap();
  await expect(page.locator('#shuffle')).toHaveAttribute('aria-pressed', 'false');
  await play(page, 2);
  await page.locator('#repeat').tap();
  await page.locator('#repeat').tap();
  await expect(page.locator('#next')).toBeEnabled();
  await seekToTail(page, 2.8);
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('video')).toHaveJSProperty('paused', false);
});

test('short songs retain at least half of their duration outside the overlap', async ({ page }) => {
  const { url } = await startLibrary('original', 3, 4);
  await page.goto(url);
  await setFade(page, 15);
  await play(page);
  await expect(page.locator('#title')).toHaveText('Song 02');
  const time = await page.locator('video').evaluate(media => media.currentTime);
  expect(time).toBeGreaterThanOrEqual(2);
  await expect(page.locator('video')).toHaveJSProperty('src', '');
  await expect(page.locator('#title')).toHaveText('Song 03');
  await expect(page.locator('audio')).toHaveJSProperty('src', '');
});

test('a late second source falls back to the ordinary transition without a duplicate skip', async ({ page }) => {
  const { url } = await startLibrary('mp3', 3, 10);
  await page.addInitScript(() => {
    const play = HTMLMediaElement.prototype.play;
    HTMLAudioElement.prototype.play = async function () {
      await new Promise(resolve => setTimeout(resolve, 1300));
      if (this.src) await play.call(this);
    };
  });
  await page.goto(url);
  await setFade(page, 2);
  await play(page);
  await seekToTail(page, 0.9);
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(1);
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect(page.locator('audio')).toHaveJSProperty('src', '');
  await expect(page.locator('[role=alert]')).toHaveCount(0);
});

async function originalMp3Library(seconds, bitrate, titles) {
  const { url, home } = await startLibrary('original', 1, seconds, 0.04, 256);
  const { library } = await graphql(url, '{ library(input:{page:0,search:"",musicOnly:false}) { items {id version} } }');
  const { id, version } = library.items[0];
  const response = await fetch(`${url}/player/media/${id}/${version}/mp3-cbr-${bitrate}`);
  const track = Buffer.from(await response.arrayBuffer());
  for (const title of titles) writeFileSync(join(home, 'Music', title + '.mp3'), track);
  return { url, size: track.length };
}

test('seeking near the end of two consecutive original MP3s continues both 15-second crossfades', async ({ page }) => {
  const { url, size } = await originalMp3Library(196, 320, ['Track A', 'Track B', 'Track C']);
  await openWithWorker(page, url, 4);
  await page.evaluate(() => {
    window.mediaErrors = [];
    document.addEventListener('error', event => {
      if (event.target instanceof HTMLMediaElement) window.mediaErrors.push(event.target.error?.message);
    }, true);
  });
  await setFade(page, 15);
  // Prefixes are read in order. The request for C proves B is already in the browser.
  const prepared = page.waitForRequest(request => {
    const query = new URL(request.url()).searchParams;
    return query.has('session') && query.get('index') === '3';
  });
  await play(page, 1);
  await prepared;
  // Hold the first post-seek update until B starts so a second prefetch cannot hide a lost prefix.
  const release = Promise.withResolvers();
  await page.route('**/graphql', async route => {
    const input = route.request().postDataJSON()?.variables?.input;
    if (input?.index !== 1 || Number(input.positionMs) < 193000 || input.seeking || input.waiting) {
      return route.continue();
    }
    const response = await route.fetch();
    await release.promise;
    await route.fulfill({ response });
  });
  try {
    await page.locator('#seek').fill('193');
    await expect(page.locator('#title')).toHaveText('Track B');
  } finally {
    release.resolve();
  }
  await expect(page.locator('video')).toHaveJSProperty('paused', false);
  await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(1);
  const source = await page.locator('#media').evaluate(media => media.currentSrc);
  const tail = page.waitForResponse(response => {
    const start = response.request().headers().range?.match(/^bytes=(\d+)-/);
    return response.url() === source && start && Number(start[1]) > size / 2;
  });
  await page.locator('#seek').fill('193');
  const response = await tail;
  expect(response.status()).toBe(206);
  expect(response.fromServiceWorker()).toBe(true);
  await expect(page.locator('#title')).toHaveText('Track C');
  await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(0.5);
  await expect(page.locator('[role=alert]')).toHaveCount(0);
  expect(await page.evaluate(() => window.mediaErrors)).toEqual([]);
});

for (const failures of [1, 2]) {
  test(`recovers original MP3 playback after ${failures} interrupted range requests during a 15-second crossfade`, async ({ page, context }) => {
    const { url, size } = await originalMp3Library(42, 128, ['Track A', 'Track B']);
    await openWithWorker(page, url, 3);
    await setFade(page, 15);
    const ranges = [];
    await context.route('**/media/**/original', route => {
      const request = route.request();
      if (request.serviceWorker()) {
        ranges.push(request.headers().range);
        if (ranges.length <= failures) return route.abort('connectionreset');
      }
      return route.continue();
    });
    const prefix = page.waitForResponse(response => response.url().includes('session=') && response.status() === 206);
    await play(page, 1);
    await (await prefix).finished();
    await seekToTail(page, 16);
    await expect(page.locator('#title')).toHaveText('Track B');
    await expect.poll(() => ranges.length).toBe(2);
    expect(ranges[0]).toBe(`bytes=320000-${size - 1}`);
    expect(ranges[1]).toBe(ranges[0]);
    if (failures === 2) {
      await expect(page.locator('audio')).toHaveJSProperty('src', '');
      await expect(page.locator('#media')).toHaveAttribute('src', /\/original\?seekable=true$/);
    }
    await expect.poll(() => page.locator('#media').evaluate(media => media.currentTime)).toBeGreaterThan(2.5);
    await expect(page.locator('[role=alert]')).toHaveCount(0);
    await expect(page.locator('#title')).toHaveText('Track B');
    expect(ranges).toHaveLength(2);
  });
}
