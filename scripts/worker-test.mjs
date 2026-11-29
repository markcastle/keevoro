// Runs the gallery's Worker for real, in Cloudflare's own runtime
// (workerd, through Miniflare), with exactly what Keevoro's Cloudflare
// gallery plugin uploads, a made-up backup in a stand-in R2 bucket and the
// Plain template as its static assets. Then it checks every rule the
// Worker keeps over HTTP, and opens the gallery in Chromium the way a
// visitor would, with and without a password.
//
//   npm run worker:test
//
// What the plugin uploaded is in scripts/worker-sample/, written by the
// gallery tests in crates/keevoro-api (they fail if it is out of date).
// Nothing here reaches the internet, and nothing is anyone's real picture.

import assert from 'node:assert/strict'
import { pbkdf2Sync } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { Miniflare } from 'miniflare'
import { chromium } from 'playwright'
import { drawing, galleryHeaders, visitor } from './template-sample.mjs'

const here = resolve(import.meta.dirname)
const repository = resolve(here, '..')
const headers = galleryHeaders()
const clip = readFileSync(join(here, 'template-sample/clip.webm'))

// ---- Setting the Worker up as Cloudflare would ----

function read(entry, folder) {
  return entry.from ? readFileSync(join(repository, entry.from)) : readFileSync(join(folder, entry.file))
}

async function start(name, { password } = {}) {
  const folder = join(here, 'worker-sample', name)
  const deployed = JSON.parse(readFileSync(join(folder, 'deployed.json'), 'utf8'))
  const metadata = deployed.metadata
  const assets = mkdtempSync(join(tmpdir(), 'keevoro-worker-'))
  for (const [address, entry] of Object.entries(deployed.assets)) {
    const file = join(assets, address)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, read(entry, folder))
  }
  // The `_headers` rules the plugin sent, read by the same parser
  // Cloudflare's own tools use.
  writeFileSync(join(assets, '_headers'), metadata.assets.config._headers)
  const modules = Object.entries(deployed.modules).map(([path, entry]) => ({
    type: 'ESModule',
    path,
    contents: read(entry, folder).toString('utf8'),
  }))
  const bindings = {}
  let bucket
  for (const b of metadata.bindings) {
    if (b.type === 'plain_text' || b.type === 'secret_text') bindings[b.name] = b.text
    if (b.type === 'r2_bucket') bucket = b
  }
  if (password) bindings.PASSWORD = password
  const config = metadata.assets.config
  const first = config.run_worker_first
  const mf = new Miniflare({
    host: '127.0.0.1',
    port: 0,
    compatibilityDate: metadata.compatibility_date,
    modules,
    modulesRoot: '/',
    bindings,
    r2Buckets: { [bucket.name]: bucket.bucket_name },
    assets: {
      directory: assets,
      binding: 'ASSETS',
      routerConfig: {
        has_user_worker: true,
        invoke_user_worker_ahead_of_assets: first === true,
        ...(Array.isArray(first) ? { static_routing: { user_worker: first } } : {}),
      },
      assetConfig: {
        html_handling: config.html_handling,
        not_found_handling: config.not_found_handling,
        has_static_routing: Array.isArray(first),
      },
    },
  })
  const url = (await mf.ready).toString().replace(/\/$/, '')
  // The made-up backup: every picture the routes name, and every one they
  // do not, so a stranger's guess has something there to find.
  const r2 = await mf.getR2Bucket(bucket.name)
  const stored = new Map()
  let n = 0
  const routes = {}
  for (const [address, entry] of Object.entries(deployed.assets)) {
    if (address.startsWith('/_keevoro/routes/')) Object.assign(routes, JSON.parse(read(entry, folder)))
  }
  const shapes = ['landscape', 'portrait', 'square']
  const bytesFor = (key) => {
    if (!stored.has(key)) {
      n += 1
      const size = key.includes('/thumb/') ? 'thumb' : 'display'
      stored.set(key, key.includes('/video/') ? clip : drawing(n % 6, shapes[n % 3], size))
    }
    return stored.get(key)
  }
  for (const [, [key]] of Object.entries(routes)) await r2.put(key, bytesFor(key))
  for (const { key } of deployed.strangers) await r2.put(key, bytesFor(key))
  return { mf, url, deployed, routes, stored, assets, link: deployed.link }
}

async function stop(running) {
  await running.mf.dispose()
  rmSync(running.assets, { recursive: true, force: true })
}

const get = (url, init = {}) => fetch(url, { redirect: 'manual', ...init })

function hasGalleryHeaders(answer, what) {
  for (const [name, value] of Object.entries(headers)) {
    assert.equal(answer.headers.get(name), value, `${what} carries ${name}`)
  }
}

async function isPlainNotFound(answer, what) {
  assert.equal(answer.status, 404, what)
  assert.equal(await answer.text(), 'Not found', `${what} says nothing about what is here`)
  hasGalleryHeaders(answer, what)
}

// ---- Anyone with the link ----

const link = await start('link')
{
  const { url, link: secret, routes, stored, deployed } = link
  const base = `${url}/${secret}`

  // Nothing outside the link, and the same plain answer everywhere.
  await isPlainNotFound(await get(`${url}/`), 'the bare address')
  await isPlainNotFound(await get(`${url}/index.html`), 'a page without the link')
  const wrong = `${secret.slice(0, -1)}${secret.endsWith('a') ? 'b' : 'a'}`
  const picture = Object.keys(routes).find((p) => p.startsWith('previews/thumb/'))
  await isPlainNotFound(await get(`${url}/${wrong}/${picture}`), 'a picture with a link one letter out')
  await isPlainNotFound(await get(`${url}/${wrong}/`), 'the gallery with a link one letter out')
  await isPlainNotFound(await get(`${url}/_keevoro/routes/0.json`), 'the routes')
  await isPlainNotFound(await get(`${base}/_keevoro/routes/0.json`), 'the routes under the link')

  // The pages and lists, as static assets with the gallery's headers.
  const moved = await get(base)
  assert.ok([307, 308].includes(moved.status), `the link without its last / moves (${moved.status})`)
  assert.equal(new URL(moved.headers.get('location'), url).pathname, `/${secret}/`)
  const page = await get(`${base}/`)
  assert.equal(page.status, 200)
  assert.match(page.headers.get('content-type'), /^text\/html/)
  hasGalleryHeaders(page, 'the gallery page')
  assert.match(await page.text(), /<script src="plain.js" defer><\/script>/)
  const gallery = await get(`${base}/gallery.json`)
  hasGalleryHeaders(gallery, 'gallery.json')
  const about = await gallery.json()
  assert.equal(about.contract, 'template@1')
  assert.equal(about.downloadOriginals, false)

  // A chosen picture: from the backup, kept for a year, with its etag.
  const thumb = await get(`${base}/${picture}`)
  assert.equal(thumb.status, 200)
  assert.equal(thumb.headers.get('content-type'), 'image/webp')
  assert.equal(thumb.headers.get('cache-control'), 'public, max-age=31536000, immutable')
  hasGalleryHeaders(thumb, 'a picture')
  const etag = thumb.headers.get('etag')
  assert.ok(etag)
  assert.deepEqual(Buffer.from(await thumb.arrayBuffer()), stored.get(routes[picture][0]))
  const again = await get(`${base}/${picture}`, { headers: { 'if-none-match': etag } })
  assert.equal(again.status, 304, 'a browser that has it is told so')
  const head = await get(`${base}/${picture}`, { method: 'HEAD' })
  assert.equal(head.status, 200)
  assert.equal(Number(head.headers.get('content-length')), stored.get(routes[picture][0]).length)

  // A video, a piece at a time, as a browser plays one.
  const video = Object.keys(routes).find((p) => p.startsWith('previews/video/'))
  const piece = await get(`${base}/${video}`, { headers: { range: 'bytes=100-199' } })
  assert.equal(piece.status, 206)
  assert.equal(piece.headers.get('content-range'), `bytes 100-199/${clip.length}`)
  assert.equal(piece.headers.get('content-type'), 'video/mp4')
  assert.deepEqual(Buffer.from(await piece.arrayBuffer()), clip.subarray(100, 200))
  const tail = await get(`${base}/${video}`, { headers: { range: 'bytes=-50' } })
  assert.equal(tail.status, 206)
  assert.equal(tail.headers.get('content-range'), `bytes ${clip.length - 50}-${clip.length - 1}/${clip.length}`)

  // Everything in the backup that was not chosen: neighbours, a whole
  // collection left out, and every original (downloads are off here).
  assert.ok(deployed.strangers.length >= 10)
  for (const stranger of deployed.strangers) {
    await isPlainNotFound(await get(`${base}/${stranger.path}`), `${stranger.path}, which was not chosen`)
  }
  const chosen = picture.match(/[0-9a-f]{16}/)[0]
  await isPlainNotFound(await get(`${base}/originals/${chosen}/IMG_0048.jpg`), 'an original with downloads off')
  await isPlainNotFound(await get(`${base}/previews/thumb/${chosen}.png`), 'a chosen picture under another ending')
  await isPlainNotFound(await get(`${base}/previews/thumb/..%2F..%2Foriginals%2Fx`), 'a path that climbs')
  const posted = await get(`${base}/${picture}`, { method: 'POST' })
  assert.equal(posted.status, 405)
}

// ---- A shared password ----

const PASSWORD = 'blue kettle garden'
const locked = await start('password')
let cookie
{
  const { url, link: secret, routes, stored, deployed } = locked
  const base = `${url}/${secret}`
  assert.equal(deployed.password, PASSWORD)
  const picture = Object.keys(routes).find((p) => p.startsWith('previews/display/'))
  const original = Object.keys(routes).find((p) => p.startsWith('originals/') && p.endsWith('.jpg'))

  // Nothing at all before the password, not even the pages.
  const asked = await get(`${base}/`, { headers: { accept: 'text/html' } })
  assert.equal(asked.status, 401)
  hasGalleryHeaders(asked, 'the sign-in page')
  const signIn = await asked.text()
  assert.match(signIn, /This gallery has a password/)
  assert.doesNotMatch(signIn, /<style|style=|<script>|<script(?![^>]*\ssrc=)|\son[a-z]+=/i, 'no script or style in the page')
  for (const path of ['gallery.json', 'list/0.json', 'plain.js', picture, original]) {
    const answer = await get(`${base}/${path}`)
    assert.equal(answer.status, 401, `${path} needs the password`)
  }
  await isPlainNotFound(await get(`${url}/`), 'the bare address')
  await isPlainNotFound(await get(`${base}/_keevoro/routes/0.json`), 'the routes')

  // Wrong guesses are limited, for each address.
  const guess = (words, from = '203.0.113.7', more = {}) =>
    get(`${base}/_signin`, { method: 'POST', body: words, headers: { 'cf-connecting-ip': from, ...more } })
  for (let n = 0; n < 5; n += 1) assert.equal((await guess(`not it ${n}`)).status, 401)
  const waiting = await guess(PASSWORD)
  assert.equal(waiting.status, 429, 'after five wrong guesses, even the right one waits')
  assert.equal(waiting.headers.get('retry-after'), '900')
  assert.equal((await guess(PASSWORD, '203.0.113.8', { origin: 'https://elsewhere.example.com' })).status, 403)

  // The right password, from another address: a signed cookie.
  const right = await guess(PASSWORD, '203.0.113.8')
  assert.equal(right.status, 204)
  const set = right.headers.get('set-cookie')
  assert.match(set, /^__Host-keevoro=\d+\.[A-Za-z0-9_-]+; Path=\/; Max-Age=2592000; HttpOnly; Secure; SameSite=Lax$/)
  cookie = set.split(';')[0]
  const signed = { headers: { cookie } }

  const gallery = await get(`${base}/gallery.json`, signed)
  assert.equal(gallery.status, 200)
  hasGalleryHeaders(gallery, 'gallery.json behind a password')
  assert.equal(gallery.headers.get('cache-control'), 'private, no-cache')
  assert.equal((await gallery.json()).downloadOriginals, true)
  const shown = await get(`${base}/${picture}`, signed)
  assert.equal(shown.status, 200)
  assert.equal(shown.headers.get('cache-control'), 'private, max-age=31536000, immutable')
  const download = await get(`${base}/${encodeURI(original)}`, signed)
  assert.equal(download.status, 200)
  assert.equal(download.headers.get('content-type'), 'image/jpeg')
  const name = routes[original][3]
  assert.equal(download.headers.get('content-disposition'), `attachment; filename="${name}"; filename*=UTF-8''${encodeURIComponent(name)}`)
  assert.deepEqual(Buffer.from(await download.arrayBuffer()), stored.get(routes[original][0]))
  for (const stranger of deployed.strangers) {
    await isPlainNotFound(await get(`${base}/${stranger.path}`, signed), `${stranger.path}, signed in but not chosen`)
  }

  // A cookie that was changed, or made up, is no use.
  const [value, signature] = cookie.split('.')
  const later = value.replace(/\d+$/, (d) => String(Number(d) + 1))
  for (const bad of [`${later}.${signature}`, `${value}.${signature.slice(1)}A`, '__Host-keevoro=99999999999.AAAA']) {
    assert.equal((await get(`${base}/gallery.json`, { headers: { cookie: bad } })).status, 401, bad)
  }
}

// ---- Changing the password signs everyone out ----

{
  const salt = Buffer.from('another-salt-16b')
  const hash = pbkdf2Sync('a new password', salt, 30000, 32, 'sha256')
  const b64 = (b) => b.toString('base64url')
  const changed = await start('password', { password: `pbkdf2-sha256$30000$${b64(salt)}$${b64(hash)}` })
  const base = `${changed.url}/${changed.link}`
  assert.equal((await get(`${base}/gallery.json`, { headers: { cookie } })).status, 401, 'the old cookie no longer works')
  const right = await get(`${base}/_signin`, { method: 'POST', body: 'a new password' })
  assert.equal(right.status, 204)
  assert.equal((await get(`${base}/_signin`, { method: 'POST', body: PASSWORD })).status, 401, 'the old password no longer works')
  await stop(changed)
}

// ---- The whole gallery, in a browser ----

const browser = await chromium.launch()

{
  // Through "localhost", which a browser treats as secure like https.
  const base = link.url.replace('127.0.0.1', 'localhost')
  const { visit, clean } = visitor(browser, base)
  const visitorPage = await visit()
  const { page } = visitorPage
  await page.goto(`${base}/${link.link}/`)
  await page.locator('.tile').first().waitFor()
  assert.equal(await page.locator('h1').innerText(), 'Family photos')
  assert.equal(await page.locator('.tile').count(), 11)
  assert.deepEqual(await page.locator('.collection-title').allInnerTexts(), ['Spain 2009', "Mum's card"])
  await page.waitForFunction(() => [...document.querySelectorAll('.thumb')].slice(0, 4).every((i) => i.complete && i.naturalWidth > 0))
  await page.locator('.tile').first().click()
  await page.locator('#viewer').waitFor({ state: 'visible' })
  await page.waitForFunction(() => document.getElementById('viewer-image').src.includes('/previews/display/'))
  assert.equal(await page.locator('#viewer-download').isVisible(), false, 'no download when the owner said no')
  await page.keyboard.press('Escape')
  await page.locator('.tile[data-index="6"]').click()
  await page.locator('#viewer-video').waitFor({ state: 'visible' })
  await page.locator('#viewer-video').evaluate((v) => {
    v.muted = true
    return v.play()
  })
  await page.waitForFunction(() => document.getElementById('viewer-video').currentTime > 0.2)
  await clean(visitorPage)
  await visitorPage.context.close()
}

{
  const base = locked.url.replace('127.0.0.1', 'localhost')
  const { visit, clean } = visitor(browser, base)
  const visitorPage = await visit()
  const { page } = visitorPage
  await page.goto(`${base}/${locked.link}/`)
  await page.locator('#password').waitFor()
  assert.equal(await page.title(), 'This gallery has a password')
  await page.locator('#password').fill('not the password')
  await page.locator('button').click()
  await page.waitForFunction(() => document.getElementById('said').textContent.length > 0)
  assert.equal(await page.locator('#said').innerText(), 'That isn’t the password. Please try again.')
  await page.locator('#password').fill(PASSWORD)
  await page.locator('button').click()
  await page.locator('.tile').first().waitFor()
  assert.equal(await page.locator('.tile').count(), 11)
  await page.locator('.tile').first().click()
  await page.locator('#viewer').waitFor({ state: 'visible' })
  const button = page.locator('#viewer-download')
  assert.equal(await button.isVisible(), true)
  const [file] = await Promise.all([page.waitForEvent('download'), button.click()])
  assert.equal(file.suggestedFilename(), 'IMG_0048.jpg')
  await page.keyboard.press('Escape')
  // The browser reports the 401 of the failed guess; nothing else may go wrong.
  await clean(visitorPage, ['401'])
  await visitorPage.context.close()
}

await browser.close()
await stop(link)
await stop(locked)
console.log('The gallery Worker keeps every rule, and the gallery works through it, with and without a password.')
