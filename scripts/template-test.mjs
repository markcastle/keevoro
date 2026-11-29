// Opens a gallery template in a real browser with a made-up gallery, under
// the exact headers the publisher will serve a gallery with, and uses it
// the way a visitor would.
//
//   npm run template:test
//   npm run template:test -- path/to/your/template
//
// It checks that nothing is blocked by the content security policy, that
// nothing is asked of anywhere but the gallery's own address, and that the
// grid, the viewer, the keyboard, a phone's width and dark mode all work.
// Screenshots go to ui/tests/template-screens/ (not committed), or to the
// folder in KEEVORO_SCREENS. With KEEVORO_TEMPLATE_PREVIEW set to a file,
// it also saves the picture a template shows when someone is choosing a
// look (how plugins/templates/plain/preview.png was made).

import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { chromium } from 'playwright'
import { galleryHeaders, makeGallery, schema, serveTemplate, validate } from './template-sample.mjs'

const folder = process.argv[2] ?? 'plugins/templates/plain'
const shots = resolve(process.env.KEEVORO_SCREENS ?? 'ui/tests/template-screens')
mkdirSync(shots, { recursive: true })

// ---- The made-up gallery follows the published contract ----

const withDownloads = makeGallery({ downloads: true })
const withoutDownloads = makeGallery({ downloads: false, settings: { accent: 'Green', columns: 'More', names: true } })
for (const sample of [withDownloads, withoutDownloads, makeGallery({ empty: true })]) {
  assert.deepEqual(validate(schema('keevoro.gallery.v1.schema.json'), sample.gallery), [])
  for (const part of sample.parts) assert.deepEqual(validate(schema('keevoro.gallery-list.v1.schema.json'), part), [])
}
assert.ok(withDownloads.gallery.items >= 300 && withDownloads.gallery.parts >= 3, 'the made-up gallery is big enough to need parts')
const headers = galleryHeaders()
assert.match(headers['content-security-policy'], /^default-src 'none'; script-src 'self';/)

// ---- Serving it ----

const served = await serveTemplate(folder, withDownloads)
const base = served.address
const browser = await chromium.launch()

/** A fresh page that notes everything that goes wrong. */
async function visit({ viewport = { width: 1280, height: 860 }, colorScheme = 'light', ...more } = {}) {
  const context = await browser.newContext({ viewport, colorScheme, acceptDownloads: true, ...more })
  const page = await context.newPage()
  const seen = { errors: [], blocked: [], elsewhere: [] }
  // Told of by the browser itself, before any of the page's own script.
  await page.addInitScript(() => {
    window.__blocked = []
    document.addEventListener('securitypolicyviolation', (e) => window.__blocked.push(`${e.violatedDirective} ${e.blockedURI}`))
  })
  page.on('pageerror', (error) => seen.errors.push(String(error)))
  page.on('console', (message) => message.type() === 'error' && seen.errors.push(message.text()))
  page.on('request', (request) => {
    const url = request.url()
    if (!url.startsWith(`${base}/`)) seen.elsewhere.push(url)
  })
  return { page, context, seen }
}

/** Nothing went wrong on the page, and nothing left the gallery. */
async function clean({ page, seen }, expectedErrors = []) {
  const blocked = await page.evaluate(() => window.__blocked)
  assert.deepEqual(blocked, [], 'nothing was blocked by the content security policy')
  const errors = seen.errors.filter((e) => !expectedErrors.some((x) => e.includes(x)))
  assert.deepEqual(errors, [], 'no errors in the console')
  assert.deepEqual(seen.elsewhere, [], 'nothing was asked of anywhere but the gallery')
}

const tiles = (page) => page.locator('.tile')
const settled = (page) =>
  page.evaluate(async () => {
    await document.fonts.ready
    const pending = [...document.images].filter((i) => i.getBoundingClientRect().top < innerHeight && !i.complete)
    await Promise.all(pending.map((i) => new Promise((done) => i.addEventListener('load', done, { once: true }) || setTimeout(done, 3000))))
    await new Promise((done) => setTimeout(done, 450))
  })
const shot = async (page, name) => {
  await settled(page)
  await page.screenshot({ path: join(shots, `${name}.png`) })
}
const noSidewaysScroll = (page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
const activeTile = (page) => page.evaluate(() => document.activeElement?.dataset?.index ?? null)
// Where focus is once the viewer has finished closing.
const focusAfterClosing = async (page, index) => {
  await page.waitForFunction((i) => document.activeElement?.dataset?.index === i, index, { timeout: 2000 }).catch(() => {})
  return activeTile(page)
}
const scrollToTheEnd = async (page, total) => {
  for (let tries = 0; tries < 40 && (await tiles(page).count()) < total; tries += 1) {
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    await page.waitForTimeout(150)
  }
}

// ---- A visitor on a computer, with downloads allowed ----

{
  const visitor = await visit()
  const { page } = visitor
  served.asked.length = 0
  await page.goto(`${base}/`)
  await page.locator('.tile').first().waitFor()
  assert.equal(await page.locator('h1').innerText(), 'Family photos')
  assert.equal(await page.title(), 'Family photos')
  assert.equal(await page.locator('#summary').innerText(), '326 photos and 2 videos, in 3 collections')
  // Only the first part of the list is fetched up front.
  const lists = () => served.asked.filter((p) => p.startsWith('/list/'))
  assert.deepEqual(lists(), ['/list/0.json'])
  assert.equal(await tiles(page).count(), 100)
  assert.equal(await page.locator('.collection-title').first().innerText(), 'Spain 2009')
  assert.equal(await page.locator('.within').first().innerText(), 'Holidays')
  assert.equal(await page.locator('.collection-about').first().innerText(), '1 July to 28 September 2009, 239 photos and 1 video')
  // A long collection is split by month.
  assert.equal(await page.locator('.collection').first().locator('.month').first().innerText(), 'July 2009')
  // Pictures say what they are, from their names.
  assert.equal(await tiles(page).first().getAttribute('aria-label'), 'Photo, IMG_0048.jpg, 1 July 2009')
  assert.equal(await page.locator('.thumb').first().getAttribute('alt'), 'IMG_0048.jpg')
  // A video has its mark and its length.
  const videoTile = page.locator('.tile[data-index="5"]')
  assert.equal(await videoTile.getAttribute('aria-label'), 'Video, MVI_0050.MOV, 6 July 2009, 0:37')
  assert.equal(await videoTile.locator('.badge').isVisible(), true)
  assert.equal(await videoTile.locator('.badge-time').innerText(), '0:37')
  // File names are not shown unless the owner chose to.
  assert.equal(await page.locator('.cell-name').first().isVisible(), false)
  await shot(page, 'light')

  // The keyboard: to the first picture, open it, move, close.
  await page.keyboard.press('Tab')
  assert.equal(await activeTile(page), '0', 'the first picture is the first thing Tab reaches')
  await page.keyboard.press('Enter')
  const viewer = page.locator('#viewer')
  await viewer.waitFor({ state: 'visible' })
  assert.equal(await page.locator('#viewer-name').innerText(), 'IMG_0048.jpg')
  assert.equal(await page.locator('#viewer-count').innerText(), '1 of 240 in Spain 2009')
  assert.equal(await page.locator('#viewer-previous').isDisabled(), true)
  await page.keyboard.press('ArrowRight')
  assert.equal(await page.locator('#viewer-name').innerText(), 'IMG_0049.jpg')
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowLeft')
  assert.equal(await page.locator('#viewer-name').innerText(), 'IMG_0049.jpg')
  // The large picture arrives, with its shape known before it does.
  await page.waitForFunction(() => document.getElementById('viewer-image').src.includes('/previews/display/'))
  assert.equal(await page.locator('#viewer-image').getAttribute('width'), '4032')
  // Downloads are allowed in this gallery, so the button is there.
  const download = page.locator('#viewer-download')
  assert.equal(await download.isVisible(), true)
  assert.equal(await download.innerText(), 'Download original')
  const [file] = await Promise.all([page.waitForEvent('download'), download.click()])
  assert.equal(file.suggestedFilename(), 'IMG_0049.jpg')
  await page.keyboard.press('Escape')
  await viewer.waitFor({ state: 'hidden' })
  assert.equal(await focusAfterClosing(page, '1'), '1', 'focus is back on the picture last shown')

  // Opened and closed without moving: back on the very picture that opened it.
  await page.locator('.tile[data-index="3"]').focus()
  await page.keyboard.press('Enter')
  await viewer.waitFor({ state: 'visible' })
  await page.keyboard.press('Escape')
  await viewer.waitFor({ state: 'hidden' })
  assert.equal(await focusAfterClosing(page, '3'), '3')

  // A video that can be played plays in the viewer.
  await videoTile.click()
  await viewer.waitFor({ state: 'visible' })
  const player = page.locator('#viewer-video')
  assert.equal(await player.isVisible(), true)
  assert.equal(await page.locator('#viewer-image').isVisible(), false)
  assert.match(await player.evaluate((v) => v.src), /\/previews\/video\/[0-9a-f]{16}\.webm$/)
  await player.evaluate((v) => {
    v.muted = true
    return v.play()
  })
  await page.waitForFunction(() => document.getElementById('viewer-video').currentTime > 0.2)
  await page.keyboard.press('Escape')
  await viewer.waitFor({ state: 'hidden' })
  assert.equal(await player.evaluate((v) => v.paused), true, 'closing stops the video')

  // The rest of the list comes as the visitor scrolls, across parts, and
  // the viewer moves across the join.
  await scrollToTheEnd(page, withDownloads.gallery.items)
  assert.equal(await tiles(page).count(), withDownloads.gallery.items)
  assert.deepEqual(lists(), ['/list/0.json', '/list/1.json', '/list/2.json', '/list/3.json'])
  assert.deepEqual(await page.locator('.collection-title').allInnerTexts(), ['Spain 2009', "Mum's card", 'Garden'])
  await page.locator('.tile[data-index="99"]').click()
  await viewer.waitFor({ state: 'visible' })
  await page.keyboard.press('ArrowRight')
  assert.equal(await page.locator('#viewer-name').innerText(), 'IMG_0147.jpg')

  // A video with nothing a browser can play is shown as a still.
  await page.keyboard.press('Escape')
  await page.locator('.tile[data-index="242"]').click()
  await viewer.waitFor({ state: 'visible' })
  assert.equal(await page.locator('#viewer-name').innerText(), 'MVI_0051.MOV')
  assert.equal(await page.locator('#viewer-video').isVisible(), false)
  assert.equal(await page.locator('#viewer-note').isVisible(), true)
  assert.match(await page.locator('#viewer-image').evaluate((i) => i.src), /\/previews\/poster\//)
  await page.keyboard.press('Escape')

  // The viewer, for the screenshot.
  await page.locator('.tile[data-index="0"]').click()
  await viewer.waitFor({ state: 'visible' })
  await page.waitForFunction(() => document.getElementById('viewer-image').src.includes('/previews/display/'))
  await shot(page, 'viewer')
  await page.keyboard.press('Escape')
  await clean(visitor)
  await visitor.context.close()
}

// ---- No downloads, the owner's choices, dark, and motion kept still ----

{
  served.sample = withoutDownloads
  const visitor = await visit({ colorScheme: 'dark', reducedMotion: 'reduce' })
  const { page } = visitor
  served.asked.length = 0
  await page.goto(`${base}/`)
  await page.locator('.tile').first().waitFor()
  assert.equal(await page.evaluate(() => document.documentElement.dataset.accent), 'green')
  assert.equal(await page.evaluate(() => document.documentElement.dataset.columns), 'more')
  assert.equal(await page.locator('.cell-name').first().isVisible(), true)
  assert.equal(await page.locator('.cell-name').first().innerText(), 'IMG_0048.jpg')
  const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor)
  assert.equal(background, 'rgb(0, 0, 0)', 'dark mode follows the system')
  const text = await page.evaluate(() => getComputedStyle(document.body).color)
  assert.equal(text, 'rgb(245, 245, 247)')
  assert.equal(await page.locator('.thumb').first().evaluate((i) => getComputedStyle(i).transitionDuration), '0s')
  await shot(page, 'dark')
  await tiles(page).first().click()
  await page.locator('#viewer').waitFor({ state: 'visible' })
  assert.equal(await page.locator('#viewer-download').isVisible(), false, 'no download when the owner said no')
  await page.keyboard.press('Escape')
  assert.equal(served.asked.some((p) => p.startsWith('/originals/')), false)
  await clean(visitor)
  await visitor.context.close()
}

// ---- A phone ----

{
  served.sample = withDownloads
  const visitor = await visit({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 })
  const { page } = visitor
  await page.goto(`${base}/`)
  await page.locator('.tile').first().waitFor()
  assert.equal(await noSidewaysScroll(page), true, 'nothing reaches past the side of a phone')
  const across = await page.evaluate(() => getComputedStyle(document.querySelector('.grid')).gridTemplateColumns.split(' ').length)
  assert.equal(across, 3, 'three pictures across a phone, as phones show them')
  await shot(page, 'phone')
  await tiles(page).first().tap()
  await page.locator('#viewer').waitFor({ state: 'visible' })
  assert.equal(await noSidewaysScroll(page), true)
  // A swipe to the left shows the next picture.
  await page.locator('#viewer-stage').evaluate((stage) => {
    const at = (type, x) => stage.dispatchEvent(new PointerEvent(type, { pointerType: 'touch', clientX: x, clientY: 400, bubbles: true }))
    at('pointerdown', 320)
    at('pointerup', 80)
  })
  assert.equal(await page.locator('#viewer-name').innerText(), 'IMG_0049.jpg')
  await shot(page, 'phone-viewer')
  await clean(visitor)
  await visitor.context.close()
}

// ---- Nothing chosen yet, and a gallery that can't be reached ----

{
  served.sample = makeGallery({ empty: true })
  const visitor = await visit()
  const { page } = visitor
  await page.goto(`${base}/`)
  await page.locator('#empty').waitFor()
  assert.equal(await page.locator('#empty h2').innerText(), 'Nothing here yet')
  assert.equal(await tiles(page).count(), 0)
  await clean(visitor)
  await visitor.context.close()
}
{
  served.sample = withDownloads
  served.broken = true
  const visitor = await visit()
  const { page } = visitor
  await page.goto(`${base}/`)
  await page.locator('#problem').waitFor()
  assert.equal(await page.locator('#problem h2').innerText(), 'This gallery couldn’t be opened')
  assert.equal(await page.evaluate(() => document.activeElement.id), 'again')
  await shot(page, 'problem')
  served.broken = false
  await page.locator('#again').click()
  await page.locator('.tile').first().waitFor()
  assert.equal(await page.locator('#problem').isVisible(), false)
  // The browser itself reports the failed fetch; nothing else may go wrong.
  await clean(visitor, ['503'])
  await visitor.context.close()
}

// ---- The picture shown when choosing a look ----

if (process.env.KEEVORO_TEMPLATE_PREVIEW) {
  const visitor = await visit({ viewport: { width: 960, height: 600 } })
  await visitor.page.goto(`${base}/`)
  await visitor.page.locator('.tile').first().waitFor()
  await settled(visitor.page)
  await visitor.page.screenshot({ path: resolve(process.env.KEEVORO_TEMPLATE_PREVIEW) })
  await visitor.context.close()
}

await browser.close()
served.server.close()
console.log(`The template works. Screenshots are in ${shots}`)
