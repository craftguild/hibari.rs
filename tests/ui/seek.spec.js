import { test, expect } from '@playwright/test';
import { graphql, startLibrary, stopLibraries, operation } from './library.js';

test.use({ serviceWorkers: 'block' });
let url;
test.beforeAll(async () => {
  ({ url } = await startLibrary('mp3', 2, [180, 20]));
  await graphql(url, 'mutation { setStartImmediately(enabled: true) }');
});
test.afterAll(stopLibraries);

async function open(page) {
  const reports = [];
  page.on('response', response => {
    if (operation('mutation UpdatePlayback')(response)) reports.push(response.request().postDataJSON().variables.input);
  });
  await page.goto(url);
  await page.locator('.track').first().click();
  const media = page.locator('#media');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0);
  await expect.poll(() => media.evaluate(node => node.buffered.length && node.buffered.end(0))).toBeGreaterThan(59);
  await expect(media).toHaveAttribute('src', /^blob:/);
  await expect.poll(() => reports.some(report => report.state === 'PLAYING')).toBe(true);
  await media.evaluate(node => { node.playbackRate = 1.5; });
  return { media, reports };
}

for (const paused of [true, false]) {
  test(`a long MP3 seeks beyond the buffer while ${paused ? 'paused' : 'playing'}`, async ({ page }) => {
    const { media, reports } = await open(page);
    if (paused) {
      await page.locator('#play').click();
      await expect.poll(() => reports.at(-1).state).toBe('PAUSED');
    }
    const before = reports.at(-1);
    const slider = page.locator('#seek');
    await slider.fill('12');
    await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThanOrEqual(12);
    await expect(media).toHaveAttribute('src', /^blob:/);
    const width = (await slider.boundingBox()).width;
    await slider.click({ position: { x: Math.round(7 + (width - 14) * 150 / 180), y: 10 } });
    await expect(media).toHaveAttribute('src', /\/mp3\?seekable=true$/);
    await expect.poll(() => media.evaluate((node, expected) => !node.seeking && node.currentTime > 149 && node.paused === expected, paused), { timeout: 12000 }).toBe(true);
    const position = await media.evaluate(node => node.currentTime);
    expect(position).toBeLessThan(152);
    await expect(media).toHaveJSProperty('playbackRate', 1.5);
    await expect.poll(() => Number(reports.at(-1).positionMs)).toBeGreaterThan(149000);
    for (const report of reports.slice(reports.indexOf(before))) {
      expect(report).toMatchObject({
        session: before.session, queue: before.queue, occurrence: before.occurrence,
        state: before.state, attempt: before.attempt,
      });
    }
    if (!paused) await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
    await expect(page.locator('#error')).toHaveCount(0);
  });
}

for (const skip of [false, true]) {
  test(`a pending seek ${skip ? 'cannot restart a skipped track' : 'uses the last requested position'}`, async ({ page }) => {
    const { media, reports } = await open(page);
    const slider = page.locator('#seek');
    const gate = Promise.withResolvers();
    const request = Promise.withResolvers();
    await page.route('**/player/media/**?seekable=true', async route => {
      request.resolve();
      await gate.promise;
      if (skip) await route.abort();
      else await route.continue();
    }, { times: 1 });
    await slider.fill('150');
    await request.promise;
    await expect.poll(() => reports.at(-1).seeking).toBe(true);
    try {
      if (skip) {
        await page.locator('#next').click();
        await expect(page.locator('#title')).toHaveText('Song 02');
      } else {
        await slider.fill('135');
        await expect(slider).toHaveValue('135');
        await page.locator('#play').click();
        await expect.poll(() => reports.at(-1).state).toBe('PAUSED');
      }
    } finally {
      gate.resolve();
    }
    if (skip) {
      await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(0.5);
      await expect(media).toHaveAttribute('src', /^blob:/);
      await expect(page.locator('#title')).toHaveText('Song 02');
    } else {
      await expect.poll(() => media.evaluate(node => node.currentTime), { timeout: 12000 }).toBeCloseTo(135, 1);
      await expect(media).toHaveJSProperty('paused', true);
      await expect.poll(() => reports.at(-1).seeking).toBe(false);
    }
    await expect(page.locator('#error')).toHaveCount(0);
  });
}
