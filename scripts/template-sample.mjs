// A made-up gallery, and a small server that shows a gallery template with
// it, under the same headers the publisher will use.
//
// Used by scripts/template-test.mjs (the browser test) and
// scripts/template-serve.mjs (for trying a template by hand). Nothing here
// is anyone's real pictures: every picture is drawn here, as a soft sky
// with a sun in it, and every name is made up.

import { createServer } from 'node:http'
import { existsSync, readFileSync, statSync } from 'node:fs'
import { extname, join, resolve, sep } from 'node:path'
import { deflateSync } from 'node:zlib'

const here = resolve(import.meta.dirname)
const repository = resolve(here, '..')

// ---- The headers, read from where the publisher reads them ----

// The headers are defined once, in Rust, in crates/keevoro-plugin, where
// the publisher finds them. They are read from that source here, so the
// test serves exactly what a real gallery will be served with.
export function galleryHeaders() {
  const source = readFileSync(join(repository, 'crates/keevoro-plugin/src/template.rs'), 'utf8')
  const policy = source.match(/pub const CONTENT_SECURITY_POLICY: &str = "([^"]+)";/)
  if (!policy) throw new Error('CONTENT_SECURITY_POLICY is not where the test expects it, in crates/keevoro-plugin/src/template.rs')
  const list = source.match(/pub const GALLERY_HEADERS: &\[\(&str, &str\)\] = &\[([\s\S]*?)\];/)
  if (!list) throw new Error('GALLERY_HEADERS is not where the test expects it, in crates/keevoro-plugin/src/template.rs')
  const headers = {}
  for (const [, name, value] of list[1].matchAll(/\("([a-z-]+)",\s*(CONTENT_SECURITY_POLICY|"[^"]*")\)/g)) {
    headers[name] = value === 'CONTENT_SECURITY_POLICY' ? policy[1] : value.slice(1, -1)
  }
  if (headers['content-security-policy'] !== policy[1] || Object.keys(headers).length < 3) {
    throw new Error('GALLERY_HEADERS could not be read from crates/keevoro-plugin/src/template.rs')
  }
  return headers
}

// ---- Drawn pictures ----

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
  return c >>> 0
})

function crc(bytes) {
  let c = 0xffffffff
  for (const b of bytes) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

function chunk(type, data) {
  const head = Buffer.alloc(8)
  head.writeUInt32BE(data.length, 0)
  head.write(type, 4, 'ascii')
  const sum = Buffer.alloc(4)
  sum.writeUInt32BE(crc(Buffer.concat([Buffer.from(type, 'ascii'), data])), 0)
  return Buffer.concat([head, data, sum])
}

function png(width, height, colourAt) {
  const raw = Buffer.alloc((width * 3 + 1) * height)
  let at = 0
  for (let y = 0; y < height; y += 1) {
    raw[at++] = 0
    for (let x = 0; x < width; x += 1) {
      const [r, g, b] = colourAt(x / width, y / height)
      raw[at++] = r
      raw[at++] = g
      raw[at++] = b
    }
  }
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header[8] = 8
  header[9] = 2
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

// Skies at different times of day: top, horizon, ground.
const skies = [
  [[86, 140, 210], [214, 226, 240], [74, 98, 72]],
  [[244, 162, 97], [255, 222, 173], [96, 74, 62]],
  [[38, 70, 120], [140, 168, 205], [40, 52, 60]],
  [[150, 196, 170], [235, 240, 214], [92, 120, 80]],
  [[198, 120, 150], [250, 210, 200], [88, 70, 92]],
  [[120, 150, 170], [226, 230, 232], [110, 104, 96]],
]
export const shapes = { landscape: [4, 3], portrait: [3, 4], square: [1, 1] }

function scene(sky, [wide, tall]) {
  const [top, horizon, ground] = skies[sky]
  const mix = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t))
  const sunX = 0.3 + (sky % 3) * 0.2
  const line = 0.68 - (sky % 2) * 0.08
  return (x, y) => {
    if (y > line) return mix(ground, [20, 24, 22], (y - line) / (1 - line) * 0.6)
    let colour = mix(top, horizon, y / line)
    const dx = (x - sunX) * wide
    const dy = (y - line * 0.62) * tall
    const d = Math.sqrt(dx * dx + dy * dy) / Math.max(wide, tall)
    if (d < 0.07) colour = mix(colour, [255, 248, 230], 0.9)
    else if (d < 0.16) colour = mix(colour, [255, 244, 220], (0.16 - d) / 0.09 * 0.35)
    return colour
  }
}

const drawn = new Map()
export function drawing(sky, shape, size) {
  const key = `${sky}/${shape}/${size}`
  if (!drawn.has(key)) {
    const [w, h] = shapes[shape]
    const long = size === 'thumb' ? 400 : 1200
    const width = w >= h ? long : Math.round((long * w) / h)
    const height = h >= w ? long : Math.round((long * h) / w)
    drawn.set(key, png(width, height, scene(sky, shapes[shape])))
  }
  return drawn.get(key)
}

// ---- The made-up gallery ----

const pixels = { landscape: [4032, 3024], portrait: [3024, 4032], square: [3024, 3024] }

/**
 * Makes gallery.json and its list, as the publisher would, following
 * crates/keevoro-index/schema/keevoro.gallery.v1.schema.json and
 * keevoro.gallery-list.v1.schema.json.
 */
export function makeGallery({ downloads = true, empty = false, perPart = 100, settings = {} } = {}) {
  const items = []
  const collections = []
  let number = 48
  const shapeOf = (n) => (n % 7 === 3 ? 'portrait' : n % 11 === 5 ? 'square' : 'landscape')
  const add = (collection, how) => {
    const n = items.length
    const shape = how.shape ?? shapeOf(n)
    const [w, h] = pixels[shape]
    const item = {
      id: (0x9f2c4be100000000n + BigInt(n)).toString(16),
      collection,
      kind: how.kind ?? 'photo',
      name: how.name ?? `IMG_${String(number++).padStart(4, '0')}.jpg`,
      w,
      h,
      ...(how.taken ? { taken: how.taken, dateSource: how.source ?? 'exif' } : {}),
      ...(how.duration ? { duration: how.duration } : {}),
      previews: how.previews ?? ['thumb', 'display'],
    }
    items.push({ ...item, sky: (Math.imul(n + 7, 2654435761) >>> 0) % skies.length, shape })
  }
  const group = (id, title, within, count, how) => {
    const start = items.length
    for (let i = 0; i < count; i += 1) add(id, how(i))
    const mine = items.slice(start)
    const days = mine.map((i) => i.taken).filter((t) => t && t.length >= 10).map((t) => t.slice(0, 10)).sort()
    collections.push({
      id,
      title,
      within,
      photos: mine.filter((i) => i.kind === 'photo').length,
      videos: mine.filter((i) => i.kind === 'video').length,
      ...(days.length ? { from: days[0], to: days[days.length - 1] } : {}),
      cover: mine[0].id,
      part: Math.floor(start / perPart),
    })
  }
  if (!empty) {
    const pad = (n) => String(n).padStart(2, '0')
    group('holidays-spain-2009', 'Spain 2009', ['Holidays'], 240, (i) => {
      const month = 7 + Math.floor(i / 90)
      const day = 1 + (i % 28)
      const taken = `2009-${pad(month)}-${pad(day)}T${pad(9 + (i % 10))}:${pad((i * 7) % 60)}:00`
      if (i === 5) {
        return { kind: 'video', name: 'MVI_0050.MOV', taken, source: 'video', duration: 37.4, previews: ['poster', 'video'] }
      }
      return { taken }
    })
    group('mum-s-card', "Mum's card", [], 64, (i) => {
      if (i === 2) return { kind: 'video', name: 'MVI_0051.MOV', taken: '2004', source: 'folder', duration: 12, previews: ['poster'] }
      return { taken: '2004', source: 'folder' }
    })
    group('garden', 'Garden', [], 24, (i) => ({ taken: `2012-05-${String(3 + i).padStart(2, '0')}T18:20:00` }))
  }
  const parts = []
  for (let at = 0; at === 0 || at < items.length; at += perPart) {
    parts.push({
      contract: 'template@1',
      part: parts.length,
      ...(parts.length === 0 ? { collections } : {}),
      items: items.slice(at, at + perPart).map(({ sky: _sky, shape: _shape, ...item }) => item),
    })
  }
  const gallery = {
    contract: 'template@1',
    title: 'Family photos',
    settings: { accent: 'Blue', columns: 'Standard', names: false, ...settings },
    downloadOriginals: downloads,
    paths: {
      list: 'list/{part}.json',
      thumb: 'previews/thumb/{id}.png',
      display: 'previews/display/{id}.png',
      poster: 'previews/poster/{id}.png',
      video: 'previews/video/{id}.webm',
      ...(downloads ? { original: 'originals/{id}/{name}' } : {}),
    },
    parts: parts.length,
    items: items.length,
    published: '2026-11-29T10:00:00Z',
  }
  return { gallery, parts, drawn: new Map(items.map((i) => [i.id, i])) }
}

// ---- The server ----

const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.avif': 'image/avif',
  '.gif': 'image/gif',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
  '.webm': 'video/webm',
}

const keevorosOwn = new Set(['plugin.toml', 'files.toml', 'signature.toml'])

/**
 * Serves a template's folder with a made-up gallery beside it. `sample`
 * can be changed while it runs (a test swaps galleries); `broken` makes
 * gallery.json answer with an error. Every request is noted in `asked`.
 */
export function serveTemplate(folder, sample, { port = 0, host = '127.0.0.1' } = {}) {
  const template = resolve(folder)
  const headers = galleryHeaders()
  const clip = readFileSync(join(here, 'template-sample/clip.webm'))
  const state = { sample, broken: false, asked: [] }
  const server = createServer((request, response) => {
    const path = decodeURIComponent(new URL(request.url, 'http://x').pathname)
    state.asked.push(path)
    const send = (status, body, type) => {
      response.writeHead(status, { ...headers, 'content-type': type, 'cache-control': 'no-store' })
      response.end(body)
    }
    const json = (value) => send(200, JSON.stringify(value), 'application/json')
    const { gallery, parts, drawn: items } = state.sample
    let m
    if (path === '/gallery.json') return state.broken ? send(503, 'Not now', 'text/plain') : json(gallery)
    if ((m = path.match(/^\/list\/(\d+)\.json$/)) && parts[Number(m[1])]) return json(parts[Number(m[1])])
    if ((m = path.match(/^\/previews\/(thumb|display|poster)\/([0-9a-f]+)\.png$/)) && items.has(m[2])) {
      const item = items.get(m[2])
      return send(200, drawing(item.sky, item.shape, m[1] === 'thumb' ? 'thumb' : 'display'), 'image/png')
    }
    if ((m = path.match(/^\/previews\/video\/([0-9a-f]+)\.webm$/)) && items.get(m[1])?.previews.includes('video')) {
      const range = /bytes=(\d+)-(\d*)/.exec(request.headers.range ?? '')
      if (range) {
        const from = Number(range[1])
        const to = range[2] ? Math.min(Number(range[2]), clip.length - 1) : clip.length - 1
        response.writeHead(206, {
          ...headers,
          'content-type': 'video/webm',
          'content-range': `bytes ${from}-${to}/${clip.length}`,
          'accept-ranges': 'bytes',
          'cache-control': 'no-store',
        })
        return response.end(clip.subarray(from, to + 1))
      }
      return send(200, clip, 'video/webm')
    }
    if ((m = path.match(/^\/originals\/([0-9a-f]+)\/(.+)$/)) && gallery.paths.original && items.get(m[1])?.name === m[2]) {
      const item = items.get(m[1])
      return send(200, drawing(item.sky, item.shape, 'display'), 'image/png')
    }
    const name = path === '/' ? 'index.html' : path.slice(1)
    const file = resolve(template, name)
    if (!file.startsWith(template + sep) || keevorosOwn.has(name) || !existsSync(file) || !statSync(file).isFile()) {
      return send(404, 'Not here', 'text/plain')
    }
    return send(200, readFileSync(file), types[extname(file).toLowerCase()] ?? 'application/octet-stream')
  })
  return new Promise((ready) => {
    server.listen(port, host, () => {
      state.server = server
      state.address = `http://${host}:${server.address().port}`
      ready(state)
    })
  })
}

// ---- Watching a page in a browser ----

/**
 * Opens pages of a gallery at `base` in `browser` (Playwright's Chromium)
 * and notes everything that goes wrong on them: errors, anything the
 * content security policy blocked, and anything asked of anywhere else.
 */
export function visitor(browser, base) {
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
    if (blocked.length) throw new Error(`The content security policy blocked: ${blocked.join(', ')}`)
    const errors = seen.errors.filter((e) => !expectedErrors.some((x) => e.includes(x)))
    if (errors.length) throw new Error(`Errors in the console: ${errors.join(' | ')}`)
    if (seen.elsewhere.length) throw new Error(`Asked of somewhere else: ${seen.elsewhere.join(', ')}`)
  }

  return { visit, clean }
}

// ---- Checking data against the published schemas ----

/**
 * A small validator for the part of JSON Schema the gallery's schemas use,
 * the same as the one in crates/keevoro-index's tests. It stops at a
 * keyword it does not know rather than pass over it.
 */
export function validate(schema, value) {
  const problems = []
  const check = (rules, v, at) => {
    if (rules === false) return problems.push(`${at}: is not allowed`)
    for (const [keyword, rule] of Object.entries(rules)) {
      switch (keyword) {
        case '$schema':
        case 'title':
        case 'description':
        case 'format':
        case '$defs':
        case 'properties':
        case 'additionalProperties':
          break
        case '$ref':
          check(schema.$defs[rule.replace('#/$defs/', '')], v, at)
          break
        case 'type': {
          const fits = [rule].flat().some((t) =>
            t === 'array' ? Array.isArray(v)
              : t === 'object' ? v !== null && typeof v === 'object' && !Array.isArray(v)
              : t === 'null' ? v === null
              : t === 'integer' ? Number.isInteger(v)
              : typeof v === t)
          if (!fits) problems.push(`${at}: should be ${[rule].flat().join(' or ')}`)
          break
        }
        case 'enum':
          if (!rule.includes(v)) problems.push(`${at}: ${JSON.stringify(v)} isn't one of ${JSON.stringify(rule)}`)
          break
        case 'const':
          if (rule !== v) problems.push(`${at}: should be ${JSON.stringify(rule)}`)
          break
        case 'minimum':
          if (typeof v === 'number' && v < rule) problems.push(`${at}: should be at least ${rule}`)
          break
        case 'required':
          if (v && typeof v === 'object') for (const name of rule) if (!(name in v)) problems.push(`${at}: ${name} is missing`)
          break
        case 'items':
          if (Array.isArray(v)) v.forEach((each, n) => check(rule, each, `${at}/${n}`))
          break
        case 'anyOf':
        case 'oneOf': {
          const passing = rule.filter((option) => {
            const before = problems.length
            check(option, v, at)
            const passed = problems.length === before
            problems.length = before
            return passed
          }).length
          if (keyword === 'oneOf' ? passing !== 1 : passing < 1) problems.push(`${at}: doesn't fit ${keyword}`)
          break
        }
        default:
          throw new Error(`The validator doesn't know ${keyword}; teach it before using it`)
      }
    }
    if (v && typeof v === 'object' && !Array.isArray(v) && (rules.properties || 'additionalProperties' in rules)) {
      for (const [name, each] of Object.entries(v)) {
        const rule = rules.properties?.[name]
        if (rule) check(rule, each, `${at}/${name}`)
        else if (rules.additionalProperties === false) problems.push(`${at}: "${name}" isn't a field it may have`)
        else if (rules.additionalProperties) check(rules.additionalProperties, each, `${at}/${name}`)
      }
    }
  }
  check(schema, value, '')
  return problems
}

export function schema(name) {
  return JSON.parse(readFileSync(join(repository, 'crates/keevoro-index/schema', name), 'utf8'))
}
