import { expect, test } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { startLibrary, stopLibraries } from './library.js';

test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });
test.afterAll(stopLibraries);

// Measure the actual audio graph on both sides of the worklet without changing the player.
async function observeAudio(page) {
  await page.addInitScript(() => {
    const connect = AudioNode.prototype.connect;
    window.graph = { sources: 0, processors: 0 };
    AudioNode.prototype.connect = function (destination, ...args) {
      if (this instanceof GainNode || this instanceof MediaElementAudioSourceNode || this instanceof AudioWorkletNode) {
        if (this instanceof MediaElementAudioSourceNode && destination instanceof GainNode) {
          window.graph.direct = true;
        }
        const meter = this.context.createAnalyser();
        connect.call(this, meter);
        if (this instanceof MediaElementAudioSourceNode) {
          window.graph.input = meter;
          window.graph.sources++;
        } else if (this instanceof AudioWorkletNode) {
          window.graph.output = meter;
          window.graph.processor = this;
          window.graph.processors++;
        } else {
          window.graph.volume = meter;
        }
      }
      return connect.call(this, destination, ...args);
    };
  });
}

async function expectLevel(page, db, stage = 'output') {
  await expect.poll(() => page.evaluate(stage => {
    const { input } = window.graph;
    const output = window.graph[stage];
    if (!input || !output) return null;
    function power(meter) {
      const data = new Float32Array(meter.fftSize);
      meter.getFloatTimeDomainData(data);
      return data.reduce((sum, sample) => sum + sample * sample, 0);
    }
    const before = power(input);
    if (before < 0.1) return null;
    const after = power(output);
    return after / before < 1e-8 ? 'silent' : Math.round(10 * Math.log10(after / before) * 10) / 10;
  }, stage)).toBe(db);
}

async function openEq(page) {
  await page.getByRole('button', { name: 'EQ', exact: true }).tap();
  const dialog = page.getByRole('dialog', { name: 'Equalizer' });
  await expect(dialog.getByRole('slider')).toHaveCount(10);
  return dialog;
}

for (const profile of ['mp3', 'opus', 'original']) {
  test(`EQ changes decoded ${profile} in place and survives a seek and a skip`, async ({ page }) => {
    const { url } = await startLibrary(profile, 2, 20, Math.PI / 24);
    await observeAudio(page);
    const streams = [];
    page.on('request', request => {
      const { pathname, searchParams } = new URL(request.url());
      if ((pathname === '/graphql' && request.postDataJSON()?.query.includes('mutation OpenQueue')) || (pathname.startsWith('/player/media/') && !searchParams.has('session'))) {
        streams.push(pathname);
      }
    });
    await page.goto(url);
    await page.locator('.track').first().tap();
    await expect(page.locator('#format')).toHaveText(profile === 'original' ? 'WAV' : profile.toUpperCase());
    await expectLevel(page, 0);
    const initial = streams.length;
    const dialog = await openEq(page);
    const toggle = dialog.getByRole('checkbox', { name: 'Enabled' });
    const band = dialog.getByRole('slider', { name: '1000 Hz' });
    await expect(toggle).not.toBeChecked();
    await band.fill('-6');
    await expectLevel(page, 0);
    await toggle.check();
    await expectLevel(page, -6);
    await toggle.uncheck();
    await expectLevel(page, 0);
    await toggle.check();
    await expectLevel(page, -6);
    expect(streams).toHaveLength(initial);
    await page.getByRole('button', { name: 'Close equalizer' }).tap();
    await page.locator('#seek').press('PageUp');
    await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(2);
    await expectLevel(page, -6);
    await page.locator('#next').tap();
    await expect(page.locator('#title')).toHaveText('Song 02');
    await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0.2);
    await expectLevel(page, -6);
    expect(await page.evaluate(() => [window.graph.sources, window.graph.processors])).toEqual([1, 1]);
    await page.reload();
    const restored = await openEq(page);
    await expect(restored.getByRole('checkbox', { name: 'Enabled' })).toBeChecked();
    await expect(restored.getByRole('slider', { name: '1000 Hz' })).toHaveValue('-6');
    await page.getByRole('button', { name: 'Close equalizer' }).tap();
    await page.locator('.track').first().tap();
    await expectLevel(page, -6);
  });
}

test('the browser EQ boosts the selected band without reducing the input or limiting peaks', async ({ page }) => {
  const { url } = await startLibrary('original', 1, 10, Math.PI / 24);
  await observeAudio(page);
  await page.goto(url);
  await page.locator('.track').first().tap();
  await expectLevel(page, 0);
  const dialog = await openEq(page);
  await dialog.getByRole('checkbox', { name: 'Enabled' }).check();
  await dialog.getByRole('slider', { name: '1000 Hz' }).fill('6');
  await expectLevel(page, 6);
  await dialog.getByRole('slider', { name: '1000 Hz' }).fill('12');
  await expectLevel(page, 12);
  await expect.poll(() => page.evaluate(() => {
    const meter = window.graph.output;
    const samples = new Float32Array(meter.fftSize);
    meter.getFloatTimeDomainData(samples);
    return Math.max(...samples);
  })).toBeGreaterThan(1.15);
});

test('volume and mute change the output after EQ and survive a track change', async ({ page }) => {
  const { url } = await startLibrary('mp3', 2, 15, Math.PI / 24);
  await observeAudio(page);
  await page.goto(url);
  const mute = page.getByRole('button', { name: 'Mute', exact: true });
  const volume = page.getByRole('slider', { name: 'Volume' });
  await expect(volume).toHaveValue('100');
  await volume.fill('50');
  await page.locator('.track').first().tap();
  await expectLevel(page, -6, 'volume');
  const dialog = await openEq(page);
  await dialog.getByRole('slider', { name: '1000 Hz' }).fill('-6');
  await dialog.getByRole('checkbox', { name: 'Enabled' }).check();
  await dialog.getByRole('button', { name: 'Close equalizer' }).tap();
  await expectLevel(page, -12, 'volume');
  await mute.tap();
  await expect(mute).toHaveAttribute('aria-pressed', 'true');
  await expect(volume).toHaveValue('0');
  await expectLevel(page, 'silent', 'volume');
  await page.locator('#next').tap();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expectLevel(page, 'silent', 'volume');
  await mute.tap();
  await expect(volume).toHaveValue('50');
  await expectLevel(page, -12, 'volume');
  await volume.press('Home');
  await expect(mute).toHaveAttribute('aria-pressed', 'true');
  await volume.press('End');
  await expect(mute).toHaveAttribute('aria-pressed', 'false');
  await expectLevel(page, -6, 'volume');
});

test('the shared dB scale lines up with touch input across all ten bands', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.goto(url);
  const dialog = await openEq(page);
  const bands = dialog.getByRole('slider');
  await expect(dialog.getByRole('button', { name: /gain/i })).toHaveCount(0);
  for (const width of [320, 390]) {
    await page.setViewportSize({ width, height: 650 });
    for (const [index, db] of [12, 6, 0, -6, -12].entries()) {
      const tick = await dialog.getByText((db > 0 ? '+' : '') + db + ' dB', { exact: true }).boundingBox();
      const band = bands.nth(index + (width === 320 ? 0 : 5));
      const bar = await band.boundingBox();
      expect(bar.height).toBeGreaterThan(128);
      await page.touchscreen.tap(bar.x + bar.width / 2, tick.y + tick.height / 2);
      await expect(band).toHaveValue(String(db));
    }
  }
});

test('presets and manual adjustments fit narrow screens and persist across reloads', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.goto(url);
  const dialog = await openEq(page);
  for (const width of [320, 390, 768, 1280]) {
    await page.setViewportSize({ width, height: 650 });
    expect(await dialog.evaluate(element => {
      const sliders = [...element.querySelectorAll('input[type="range"]')];
      const box = element.getBoundingClientRect();
      return sliders.every(input => {
        const rect = input.getBoundingClientRect();
        return rect.left >= box.left && rect.right <= box.right && rect.height > rect.width && rect.bottom <= box.bottom;
      });
    })).toBe(true);
  }
  const preset = dialog.getByRole('button', { name: 'Preset', exact: true });
  await preset.tap();
  await expect(dialog.getByRole('option')).toHaveText([
    'Flat', 'Bass Boost', 'Treble Boost', 'Vocal', 'Speech', 'Warm', 'Rock', 'Pop', 'Jazz', 'Classical', 'Electronic',
  ]);
  await dialog.getByRole('option', { name: 'Rock' }).tap();
  const band = dialog.getByRole('slider', { name: '1000 Hz' });
  await band.press('ArrowUp');
  await expect(band).toHaveValue('0.5');
  await expect(preset).toHaveText('Custom');
  await expect(band).toHaveCSS('outline-style', 'solid');
  await preset.focus();
  await expect(preset).toHaveCSS('outline-style', 'solid');
  await page.keyboard.press('Tab');
  const name = dialog.getByRole('textbox', { name: 'Preset name' });
  await expect(name).toBeFocused();
  await expect(name).toHaveCSS('outline-style', 'none');
  await name.fill('Headphones');
  await dialog.getByRole('button', { name: 'Save', exact: true }).tap();
  await band.press('ArrowUp');
  await dialog.getByRole('button', { name: 'Update' }).tap();
  await expect(band).toHaveValue('1');
  await dialog.getByRole('button', { name: 'Reset', exact: true }).tap();
  await expect(preset).toHaveText('Flat');
  await expect(band).toHaveValue('0');
  await page.reload();
  await openEq(page);
  await preset.press('Enter');
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await expect(preset).toHaveText('Headphones');
  await expect(band).toHaveValue('1');
  await dialog.getByRole('button', { name: 'Delete' }).tap();
  await expect(preset).toHaveText('Custom');
  await preset.tap();
  await expect(dialog.getByRole('option')).toHaveCount(11);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
});

test('the preset menu opens outside the dialog and follows its trigger on resize and scroll', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.goto(url);
  const dialog = await openEq(page);
  const trigger = dialog.getByRole('button', { name: 'Preset', exact: true });
  const list = dialog.getByRole('listbox');
  const position = () => list.evaluate(popup => {
    const box = popup.getBoundingClientRect();
    const button = document.querySelector('[aria-controls="eq-presets"]').getBoundingClientRect();
    const modal = popup.closest('dialog').getBoundingClientRect();
    return {
      aligned: box.left === button.left && box.right === button.right,
      visible: box.top >= 0 && box.bottom <= innerHeight &&
        popup.contains(document.elementFromPoint(box.left + box.width / 2, box.bottom - 10)),
      inside: box.top >= modal.top && box.bottom <= modal.bottom,
      direction: box.top >= button.bottom ? 'below' : box.bottom <= button.top ? 'above' : 'overlap',
    };
  });
  await page.setViewportSize({ width: 320, height: 650 });
  await trigger.tap();
  await expect(list).toHaveCSS('scrollbar-width', 'none');
  await expect.poll(position).toMatchObject({ aligned: true, visible: true, direction: 'above' });
  await page.setViewportSize({ width: 1280, height: 1024 });
  await expect.poll(position).toEqual({ aligned: true, visible: true, direction: 'below', inside: false });
  await page.setViewportSize({ width: 844, height: 390 });
  await expect(trigger).toBeInViewport({ ratio: 1 });
  await expect.poll(position).toMatchObject({ aligned: true, visible: true, direction: 'above' });
  await page.keyboard.press('End');
  await expect(list.getByRole('option', { name: 'Electronic' })).toBeInViewport();
  await page.keyboard.press('Enter');
  await expect(trigger).toHaveText('Electronic');
  await expect(trigger).toBeFocused();
  await trigger.tap();
  await expect.poll(position).toMatchObject({ aligned: true, visible: true, direction: 'above' });
  await dialog.locator('header + div').evaluate(container => { container.scrollTop -= 24; });
  await expect.poll(position).toMatchObject({ aligned: true, visible: true, direction: 'above' });
  await dialog.getByRole('checkbox', { name: 'Enabled' }).tap();
  await expect(list).toBeHidden();
  await expect(dialog).toBeVisible();
});

test('an interrupted audio context pauses the track and resumes only its own interruption', async ({ page }) => {
  const { url } = await startLibrary('mp3', 2, 15);
  await observeAudio(page);
  await page.goto(url);
  const media = page.locator('video');
  await page.locator('.track').first().tap();
  await expectLevel(page, 0);
  const suspend = () => page.evaluate(() => window.graph.processor.context.suspend());
  const resume = () => page.evaluate(() => window.graph.processor.context.resume());
  await suspend();
  await expect(media).toHaveJSProperty('paused', true);
  const position = await media.evaluate(node => node.currentTime);
  await resume();
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(position);
  await page.getByRole('button', { name: 'Pause' }).tap();
  await suspend();
  await resume();
  await expect(media).toHaveJSProperty('paused', true);
  await page.getByRole('button', { name: 'Play', exact: true }).tap();
  await expect(media).toHaveJSProperty('paused', false);
  await suspend();
  await expect(media).toHaveJSProperty('paused', true);
  await page.locator('#next').tap();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expectLevel(page, 0);
  await expect(media).toHaveJSProperty('paused', false);
});

test('a failed Wasm load leaves normal playback available and reports the failure', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.route('**/eq.wasm', route => route.abort());
  await page.goto(url);
  await expect(page.getByRole('alert')).toContainText('EQ unavailable');
  await page.getByRole('slider', { name: 'Volume' }).fill('40');
  await page.getByRole('button', { name: 'Mute' }).tap();
  await page.locator('.track').tap();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await expect(page.locator('video')).toHaveJSProperty('muted', true);
  await page.getByRole('button', { name: 'Mute' }).tap();
  await expect(page.locator('video')).toHaveJSProperty('muted', false);
  await expect(page.locator('video')).toHaveJSProperty('volume', 0.4);
  await page.getByRole('button', { name: 'EQ', exact: true }).tap();
  await expect(page.getByRole('dialog').getByRole('alert')).toContainText('Playing without EQ');
});

test('a processor failure bypasses EQ and keeps the selected volume', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1, 15);
  await observeAudio(page);
  await page.goto(url);
  await page.locator('.track').tap();
  await expectLevel(page, 0);
  const media = page.locator('video');
  const before = await media.evaluate(node => node.currentTime);
  await page.getByRole('slider', { name: 'Volume' }).fill('50');
  await page.evaluate(() => window.graph.processor.dispatchEvent(new ErrorEvent('processorerror')));
  await expect(page.getByRole('alert')).toContainText('EQ unavailable');
  await expect.poll(() => media.evaluate(node => node.currentTime)).toBeGreaterThan(before);
  expect(await page.evaluate(() => window.graph.direct)).toBe(true);
  await expectLevel(page, -6, 'volume');
});

test('invalid saved settings are discarded and storage failure keeps the current tab usable', async ({ page }) => {
  const { url } = await startLibrary('mp3', 1);
  await page.addInitScript(() => {
    localStorage.setItem('hibari.eq.v1', JSON.stringify({
      enabled: true,
      gains: Array(10).fill(50),
      saved: [{ name: 'Damaged', gains: [] }, { name: 'Valid', gains: Array(10).fill(-1) }],
    }));
    Storage.prototype.setItem = () => { throw new DOMException('Storage unavailable'); };
  });
  await page.goto(url);
  const dialog = await openEq(page);
  const toggle = dialog.getByRole('checkbox', { name: 'Enabled' });
  await expect(toggle).not.toBeChecked();
  await dialog.getByRole('button', { name: 'Preset', exact: true }).tap();
  await expect(dialog.getByRole('option', { name: 'Damaged' })).toHaveCount(0);
  await dialog.getByRole('option', { name: 'Valid' }).tap();
  await toggle.check();
  await expect(dialog.getByRole('status').filter({ hasText: 'only in this tab' })).toBeVisible();
  await expect(dialog.getByRole('slider', { name: '1000 Hz' })).toHaveValue('-1');
});

test('video and the next song use the same EQ processor', async ({ page }) => {
  const { url, home } = await startLibrary('mp3', 1);
  writeFileSync(join(home, 'Movies', 'Clip.mp4'), readFileSync('tests/fixtures/silent.mp4'));
  await observeAudio(page);
  await page.goto(url);
  const dialog = await openEq(page);
  await dialog.getByRole('checkbox', { name: 'Enabled' }).check();
  await dialog.getByRole('slider', { name: '1000 Hz' }).fill('-3');
  await page.getByRole('button', { name: 'Close equalizer' }).tap();
  await page.locator('.track').filter({ hasText: 'Silent test' }).tap();
  await expect(page.locator('video')).toBeVisible();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  await page.getByRole('checkbox', { name: 'Music Only' }).check();
  await expect(page.locator('#format')).toHaveText('MP4');
  await expect(page.locator('#format')).toHaveText('MP3');
  await expect(page.locator('video')).toBeHidden();
  await expect.poll(() => page.locator('video').evaluate(media => media.currentTime)).toBeGreaterThan(0);
  expect(await page.evaluate(() => [window.graph.sources, window.graph.processors])).toEqual([1, 1]);
  await openEq(page);
  await expect(dialog.getByRole('slider', { name: '1000 Hz' })).toHaveValue('-3');
});
