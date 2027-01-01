import { test, expect } from '@playwright/test';
import { copyFileSync, mkdirSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { startLibrary, stopLibraries } from './library.js';

let url;
test.beforeAll(async () => {
  const library = await startLibrary('mp3', 105, 20);
  url = library.url;
  mkdirSync(join(library.home, 'Music', 'Nested'));
  renameSync(join(library.home, 'Music', 'Song 105.wav'), join(library.home, 'Music', 'Nested', 'Song 105.wav'));
  copyFileSync('tests/fixtures/cover.flac', join(library.home, 'Music', 'Artwork.flac'));
  copyFileSync('tests/fixtures/silent.mp4', join(library.home, 'Movies', 'Clip.mp4'));
});
test.afterAll(stopLibraries);

async function open(page) {
  await page.goto(url);
  await expect(page.locator('#count')).toHaveText('107 items');
  await page.locator('#search').fill('Song');
  await expect(page.locator('#count')).toHaveText('105 items');
}

async function add(page, row) {
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Add to Queue' }).click();
  await expect(page.locator('#media-list')).toHaveAttribute('aria-busy', 'false');
}

test('sidebar adds the filtered group in default order without selecting or expanding the row', async ({ page }) => {
  await open(page);
  const tree = page.getByRole('tree');
  const music = tree.getByRole('treeitem', { name: 'Music', exact: true });
  const all = tree.getByRole('treeitem', { name: 'All Media' });
  const title = page.getByRole('button', { name: 'Title', exact: true });
  await title.click();
  await title.click();
  await expect(page.locator('.track strong').first()).toHaveText('Song 105');
  await add(page, music.locator('.tree-row').first());
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(music).toHaveAttribute('aria-expanded', 'false');
  await expect(all).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('.track strong').first()).toHaveText('Song 105');
  await page.locator('#queue').click();
  const list = page.locator('#queue-panel [data-occurrence]');
  await expect(list.nth(1)).toContainText('Song 02');
  await page.locator('#repeat').press('Enter');
  await expect(list).toHaveCount(1);
  await page.locator('#search').fill('Song 10');
  await expect(page.locator('#count')).toHaveText('7 items');
  await page.getByRole('radio', { name: 'Artists' }).check();
  const unknown = tree.getByRole('treeitem', { name: 'Unknown Artist' });
  await unknown.press('Shift+F10');
  await page.getByRole('menuitem', { name: 'Add to Queue' }).press('Enter');
  await expect(page.locator('#repeat')).toHaveAttribute('aria-label', 'Repeat off');
  await expect(list.nth(1)).toContainText('Song 10');
  await expect(list.nth(2)).toContainText('Song 100');
  await expect(list.nth(7)).toContainText('Song 105');
  await expect(list.nth(8)).toContainText('Song 02');
  await expect(unknown).toHaveAttribute('aria-selected', 'false');
  await expect(page.locator('#error')).toHaveCount(0);
});

test('All Media respects Music Only and an empty group leaves playback intact', async ({ page }) => {
  await page.goto(url);
  await expect(page.locator('#count')).toHaveText('107 items');
  const all = page.getByRole('treeitem', { name: 'All Media' });
  const movies = page.getByRole('treeitem', { name: 'Movies', exact: true });
  await page.locator('#audio-only').check();
  await expect(page.locator('#count')).toHaveText('106 items');
  await add(page, all);
  await expect(page.locator('#title')).toHaveText('Artwork');
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  await add(page, movies.locator('.tree-row').first());
  await expect(page.getByRole('alert')).toHaveText('No playable items match this selection.');
  await expect(page.locator('#title')).toHaveText('Artwork');
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  await page.locator('#queue').click();
  await expect(page.locator('#queue-panel [data-occurrence]').nth(1)).toContainText('Song 01');
});

test('a paused shuffled queue keeps its current song and adds All Media in order from Artists', async ({ page }) => {
  await open(page);
  await page.locator('.track').nth(3).click();
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  await page.locator('#play').click();
  await page.locator('#shuffle').click();
  await expect(page.locator('#shuffle')).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('radio', { name: 'Artists' }).check();
  await page.locator('#search').fill('Song 01');
  await expect(page.locator('.track')).toHaveCount(1);
  await add(page, page.getByRole('treeitem', { name: 'All Media' }));
  await expect(page.locator('#title')).toHaveText('Song 04');
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Play');
  await expect(page.locator('#shuffle')).toHaveAttribute('aria-pressed', 'true');
  await page.locator('#queue').click();
  await expect(page.locator('#queue-panel [data-occurrence]').nth(1)).toContainText('Song 01');
  await page.locator('#next').press('Enter');
  await expect(page.locator('#title')).toHaveText('Song 01');
});

test('Shuffle requires a different playable item after queue removals', async ({ page }) => {
  const library = await startLibrary('mp3', 3, 20);
  await page.goto(library.url);
  await expect(page.locator('.track')).toHaveCount(3);
  await page.locator('.track').first().click();
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  const shuffle = page.locator('#shuffle');
  await expect(shuffle).toBeEnabled();
  await page.locator('#queue').click();
  const list = page.locator('#queue-panel [data-occurrence]');
  await expect(list).toHaveCount(3);
  for (const remaining of [2, 1]) {
    await list.last().click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Remove from Queue' }).click();
    await expect(list).toHaveCount(remaining);
  }
  await expect(shuffle).toBeDisabled();
  await expect(page.locator('#title')).toHaveText('Song 01');
  await page.locator('#queue').click();
  await add(page, page.locator('.track').nth(1));
  await expect(shuffle).toBeEnabled();
});

test('queue opens empty, starts a selection and keeps duplicate additions in FIFO order', async ({ page }) => {
  await open(page);
  const queue = page.locator('#queue-panel');
  const list = queue.locator('[data-occurrence]');
  const rows = page.locator('.track');
  await page.locator('#queue').click();
  const empty = queue.getByRole('status');
  await expect(empty).toHaveText('Your queue is empty');
  await expect(empty.locator('svg')).toBeVisible();
  for (const width of [390, 1024]) {
    await page.setViewportSize({ width, height: 800 });
    // The resize handler repositions the popover on the next frame.
    await expect(queue).toHaveCSS('width', width === 390 ? '374px' : '384px');
    const { panel, header, icon, label } = await queue.evaluate(element => {
      const bounds = selector => element.querySelector(selector).getBoundingClientRect().toJSON();
      return {
        panel: element.getBoundingClientRect().toJSON(),
        header: bounds('header'),
        icon: bounds('[role="status"] svg'),
        label: bounds('[role="status"] p'),
      };
    });
    const centerX = panel.x + panel.width / 2;
    const centerY = (header.y + header.height + panel.y + panel.height) / 2;
    expect(Math.abs(icon.x + icon.width / 2 - centerX)).toBeLessThan(1);
    expect(Math.abs(label.x + label.width / 2 - centerX)).toBeLessThan(1);
    expect(Math.abs((icon.y + label.y + label.height) / 2 - centerY)).toBeLessThan(1);
  }
  await page.keyboard.press('Escape');
  await expect(queue).toBeVisible();
  await page.locator('#queue').click();
  await expect(queue).toBeHidden();
  await expect(page.locator('#queue')).toHaveAttribute('aria-expanded', 'false');
  await page.locator('#queue').click();
  await expect(queue).toBeVisible();
  await page.getByRole('button', { name: 'Close queue' }).click();
  await expect(queue).toBeHidden();
  await add(page, rows.first());
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  await page.locator('#repeat').press('Enter');
  await page.locator('#queue').click();
  await expect(list).toHaveCount(1);
  await list.first().click({ button: 'right', force: true });
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.getByRole('button', { name: 'Close queue' }).click();
  await add(page, rows.nth(3));
  await add(page, rows.nth(4));
  await add(page, rows.nth(3));
  await expect(page.locator('#repeat')).toHaveAttribute('aria-label', 'Repeat off');
  await page.locator('#queue').click();
  await expect(list.locator('strong')).toHaveText(Array.from({ length: 50 }, (_, index) =>
    'Song ' + String([1, 4, 5, 4][index] ?? index - 2).padStart(2, '0')));
  await list.nth(3).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from Queue' }).click();
  await expect(list.locator('strong').nth(3)).toHaveText('Song 02');
  await list.nth(2).click();
  await expect(page.locator('#title')).toHaveText('Song 05');
  await expect(list.first()).toHaveAttribute('aria-current', 'true');
  await expect(list.first()).toContainText('Song 05');
  await expect(list.nth(1)).toContainText('Song 02');
  await page.locator('#prev').press('Enter');
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('#next')).toBeEnabled();
  await page.locator('#next').press('Enter');
  await expect(page.locator('#title')).toHaveText('Song 05');
  await expect(page.locator('#next')).toBeEnabled();
  await page.locator('#next').press('Enter');
  await expect(page.locator('#title')).toHaveText('Song 02');
  await expect(queue).toBeVisible();
  await page.locator('#search').click();
  await expect(queue).toBeVisible();
  await rows.first().click();
  await expect(list.first()).toContainText('Song 01');
  await expect(list.nth(1)).toContainText('Song 02');
  await expect(page.locator('#error')).toHaveCount(0);
});

test('queue loads 50 rows at a time, preserves the visible track and bounds the rendered window', async ({ page }) => {
  const requests = [];
  page.on('request', request => {
    if (request.url().endsWith('/graphql') && request.postDataJSON()?.query.includes('query QueuePage')) {
      requests.push(request.postDataJSON().variables.after);
    }
  });
  await open(page);
  await page.locator('.track').first().click();
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  expect(requests).toEqual([]);
  await page.locator('#queue').click();
  const list = page.locator('#queue-panel [data-occurrence]');
  const scroll = list.first().locator('..');
  const bottom = () => scroll.evaluate(element => { element.scrollTop = element.scrollHeight; });
  await expect(list).toHaveCount(50);
  await expect(scroll).toHaveCSS('scrollbar-width', 'none');
  await bottom();
  await expect(list).toHaveCount(100);
  await bottom();
  await expect(list).toHaveCount(105);
  await expect(list.last()).toContainText('Song 105');
  expect(requests).toEqual([null, '49', '99']);
  await page.locator('#repeat').press('Enter');
  await expect(list).toHaveCount(1);
  await page.locator('#repeat').press('Enter');
  await expect(list).toHaveCount(50);
  await bottom();
  await expect(list).toHaveCount(100);
  await bottom();
  await expect(list).toHaveCount(150);
  await bottom();
  await expect(list.last()).toHaveAttribute('data-occurrence', '199');
  await expect(list).toHaveCount(150);
  await expect(list.first()).toHaveAttribute('data-occurrence', '50');
  const anchor = page.locator('[data-occurrence="145"]');
  const y = (await anchor.boundingBox()).y;
  await expect(page.locator('#next')).toBeEnabled();
  // Scroll while the new current track's page is still in flight.
  let release;
  const waiting = new Promise(resolve => { release = resolve; });
  await page.route('**/graphql', async route => {
    const { query, variables } = route.request().postDataJSON();
    if (query.includes('query QueuePage') && variables.input.current === '1' && variables.after === '49') {
      await waiting;
    }
    await route.continue();
  });
  try {
    await page.locator('#next').press('Enter');
    await expect(page.locator('#title')).toHaveText('Song 02');
    await expect.poll(() => requests.at(-1)).toBe('49');
    await expect(list.nth(95)).toHaveAttribute('data-occurrence', '145');
    await expect.poll(async () => (await anchor.boundingBox())?.y).toBe(y);
    await scroll.evaluate(element => { element.scrollTop = 0; });
    await expect(scroll).toHaveJSProperty('scrollTop', 0);
  } finally {
    release();
  }
  await expect(list.first()).toHaveAttribute('data-occurrence', '1');
  await expect(scroll).toHaveJSProperty('scrollTop', 0);
  await list.nth(1).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from Queue' }).click();
  await expect(list.nth(1)).toContainText('Song 04');
  await expect(page.locator('#error')).toHaveCount(0);
});

test('queue preserves manual inserts after going back, changing shuffle and restoring videos', async ({ page }) => {
  await open(page);
  const list = page.locator('#queue-panel [data-occurrence]');
  const rows = page.locator('.track');
  await rows.first().click();
  await expect(page.locator('#play')).toHaveAttribute('aria-label', 'Pause');
  await page.locator('#next').click();
  await expect(page.locator('#title')).toHaveText('Song 02');
  await page.locator('#prev').click();
  await expect(page.locator('#title')).toHaveText('Song 01');
  await page.locator('#search').fill('Silent test');
  await expect(rows).toHaveCount(1);
  await add(page, rows.first());
  await page.locator('#search').fill('Song');
  await expect(rows).toHaveCount(50);
  await add(page, rows.nth(7));
  await page.locator('#queue').click();
  await expect(list.nth(1)).toContainText('Silent test');
  await expect(list.nth(2)).toContainText('Song 08');
  await expect(list.nth(3)).toContainText('Song 02');
  await page.locator('#shuffle').press('Enter');
  await expect(page.locator('#shuffle')).toHaveAttribute('aria-pressed', 'true');
  await expect(list.nth(1)).toContainText('Silent test');
  await expect(list.nth(2)).toContainText('Song 08');
  await page.locator('#audio-only').press('Space');
  await expect(list.nth(1)).toContainText('Song 08');
  await page.locator('#audio-only').press('Space');
  await expect(list.nth(1)).toContainText('Silent test');
  await expect(page.locator('#title')).toHaveText('Song 01');
  await expect(page.locator('#error')).toHaveCount(0);
});

test('scrolling closes library menus without selecting an item or starting playback', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 650 });
  await open(page);
  const menu = page.getByRole('menu');
  const list = page.locator('#media-list > div:has(#tracks)');
  const first = page.locator('.track').first();
  await expect(list).toHaveCSS('scrollbar-width', 'none');
  await first.click({ button: 'right' });
  await expect(menu).toBeVisible();
  await list.evaluate(element => { element.scrollLeft = 80; });
  await expect(menu).toBeHidden();
  expect(await list.evaluate(element => element.scrollLeft)).toBeGreaterThan(0);
  await first.click({ button: 'right' });
  await expect(menu).toBeVisible();
  const bounds = await list.boundingBox();
  await page.mouse.move(bounds.x + 10, bounds.y + bounds.height - 10);
  await page.mouse.wheel(0, 120);
  await expect(menu).toBeHidden();
  await expect.poll(() => list.evaluate(element => element.scrollTop)).toBeGreaterThan(0);

  await page.locator('[aria-controls="library-options"]').click();
  const tree = page.getByRole('tree');
  const music = tree.getByRole('treeitem', { name: 'Music', exact: true });
  await expect(tree).toHaveCSS('scrollbar-width', 'none');
  await music.locator('.tree-row > span').first().click();
  await expect(music).toHaveAttribute('aria-expanded', 'true');
  await music.locator('.tree-row').first().click({ button: 'right' });
  await expect(menu.getByRole('menuitem')).toHaveText('Add to Queue');
  await expect(menu.getByRole('separator')).toHaveCount(0);
  await tree.evaluate(element => { element.scrollTop = element.scrollHeight; });
  await expect(menu).toBeHidden();
  expect(await tree.evaluate(element => element.scrollTop)).toBeGreaterThan(0);
  await expect(music).toHaveAttribute('aria-expanded', 'true');
  await expect(music).toHaveAttribute('aria-selected', 'false');
  await expect(page.locator('#title')).toHaveCount(0);
});

test('track menu shows original details and copies both labels with a selectable fallback', async ({ page }) => {
  await page.addInitScript(() => {
    window.copied = [];
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: async text => {
      if (window.denyCopy) throw new Error('Denied');
      window.copied.push(text);
    } } });
  });
  await page.goto(url);
  await expect(page.locator('#count')).toHaveText('107 items');
  const video = page.locator('.track').filter({ hasText: 'Silent test' });
  await video.locator('button').press('Shift+F10');
  await expect(page.getByRole('menuitem')).toHaveText(['Add to Queue', 'File Information', 'Copy Title', 'Copy Title and Artist']);
  const separator = page.getByRole('separator');
  await expect(separator).toBeVisible();
  await expect(separator.locator('xpath=preceding-sibling::*[1]')).toHaveText('File Information');
  await expect(separator.locator('xpath=following-sibling::*[1]')).toHaveText('Copy Title');
  await page.getByRole('menuitem', { name: 'File Information', exact: true }).click();
  const info = page.getByRole('dialog', { name: 'File Information' });
  await expect(info).toContainText('CraftGuild');
  await expect(info).toContainText('Tests');
  await expect(info.getByRole('heading', { level: 3 })).toHaveText(['Tags', 'File', 'Audio', 'Video']);
  const videoDetails = info.locator('section').filter({ has: page.getByRole('heading', { name: 'Video' }) });
  await expect(videoDetails).toContainText('Codec');
  await expect(videoDetails).toContainText('Resolution');
  await expect(videoDetails).not.toContainText('No video track');
  await page.keyboard.press('Escape');
  const copy = async (row, label) => {
    await row.click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Copy ' + label, exact: true }).click();
  };
  await copy(video, 'Title');
  await copy(video, 'Title and Artist');
  await expect.poll(() => page.evaluate(() => window.copied)).toEqual(['Silent test', 'Silent test CraftGuild']);
  await page.evaluate(() => { window.denyCopy = true; });
  await copy(page.locator('.track').filter({ hasText: 'Song 01' }), 'Title and Artist');
  const text = page.getByRole('textbox', { name: 'Text to copy' });
  await expect(text).toHaveValue('Song 01');
  expect(await text.evaluate(field => field.selectionEnd - field.selectionStart)).toBe(7);
  await page.keyboard.press('Escape');
  const cover = page.locator('.track').filter({ has: page.locator('img') });
  await cover.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'File Information', exact: true }).click();
  await expect.poll(() => info.locator('img').evaluate(image => image.naturalWidth)).toBeGreaterThan(0);
  await expect(info).toContainText('Bit depth');
  await expect(info.getByRole('heading', { level: 3 })).toHaveText(['Tags', 'File', 'Audio', 'Video']);
  await expect(videoDetails).toContainText('No video track');
  await expect(page.locator('#title')).toHaveCount(0);
});

test.describe('touch queue', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });
  test('a long press on a folder adds its tracks without selecting it', async ({ page }) => {
    await open(page);
    await page.locator('[aria-controls="library-options"]').tap();
    const music = page.getByRole('treeitem', { name: 'Music', exact: true });
    const box = await music.boundingBox();
    const touch = await page.context().newCDPSession(page);
    const point = { x: box.x + 60, y: box.y + 20 };
    await touch.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
    await expect(page.getByRole('menu')).toBeVisible();
    await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect(music).toHaveAttribute('aria-selected', 'false');
    await expect(page.locator('#title')).toHaveCount(0);
    await page.getByRole('menuitem', { name: 'Add to Queue' }).tap();
    await expect(page.locator('#title')).toHaveText('Song 01');
    await expect(music).toHaveAttribute('aria-selected', 'false');
  });

  test('a long press opens the menu without playing and the panel fits the screen', async ({ page }) => {
    await open(page);
    const row = page.locator('.track').first();
    const box = await row.boundingBox();
    const touch = await page.context().newCDPSession(page);
    const point = { x: box.x + 40, y: box.y + 25 };
    await touch.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
    await expect(page.getByRole('menu')).toBeVisible();
    await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect(page.locator('#title')).toHaveCount(0);
    await page.getByRole('menuitem', { name: 'Add to Queue' }).tap();
    await expect(page.locator('#title')).toHaveText('Song 01');
    await page.locator('#queue').tap();
    const queue = page.locator('#queue-panel');
    await expect(queue.locator('[data-occurrence]')).toHaveCount(50);
    const panel = await queue.boundingBox();
    const button = await page.locator('#queue').boundingBox();
    expect(panel.width).toBeGreaterThan(360);
    expect(panel.y).toBeLessThan(20);
    expect(panel.y + panel.height).toBeLessThan(button.y);
    await page.locator('#queue').tap();
    await expect(queue).toBeHidden();
    await expect(page.locator('#queue')).toHaveAttribute('aria-pressed', 'false');
  });
});
