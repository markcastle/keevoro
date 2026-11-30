// The Worker that stands in front of a Keevoro backup and hands over only
// what its owner chose to show.
//
// Keevoro's Cloudflare gallery publisher uploads this file as it is, with
// two small modules beside it: headers.js, the headers every answer
// carries (made from GALLERY_HEADERS in crates/keevoro-plugin), and
// signin.js, the page that asks for a shared password.
//
// What it is given (its "bindings"):
//   ASSETS      the gallery's pages, styles, lists and route files, uploaded
//               as Workers static assets
//   BACKUP      the backup's bucket in R2, which stays private
//   GALLERY     a little JSON: the link, how many route files there are,
//               whether a password is asked for
//   PASSWORD    the scrambled form of the shared password, if there is one
//   COOKIE_KEY  random bytes for signing who has given the password
//
// The rules it keeps:
//   - Nothing is answered outside /<link>/, where <link> is a long random
//     name Keevoro made. Anything else gets the same plain 404, which says
//     nothing about what is here.
//   - A picture is handed over only if its address is in the gallery's
//     routes, which list the chosen pictures and nothing else. The routes
//     are split into small files by a hash of the address, so one request
//     reads one small file, and each is kept in memory once read.
//   - With a password, nothing at all is handed over until it is given.
//   - It writes no log, counts nobody and asks nothing of anywhere else.
//     Visitors' addresses are held in memory for a few minutes only, to
//     slow down someone guessing the password.

import { GALLERY_HEADERS } from './headers.js'
import { SIGN_IN_PAGE, SIGN_IN_SCRIPT, SIGN_IN_STYLE } from './signin.js'

/** How long a visitor who gave the password stays signed in. */
const SIGNED_IN_SECONDS = 30 * 24 * 60 * 60
/** Wrong guesses allowed from one address before it has to wait. */
const GUESSES = 5
/** How long that wait is, and how long guesses are remembered. */
const GUESS_WINDOW_SECONDS = 15 * 60
/** The cookie that says a visitor gave the password. */
const COOKIE = '__Host-keevoro'
/** Previews never change once made: keep them for a year. */
const FOREVER = 'max-age=31536000, immutable'

// Only the default export: the Workers runtime refuses a main module that
// exports anything but handlers.

// Read once for each copy of the Worker in memory.
let settings
const routeFiles = new Map()
const guesses = new Map()
let signingKey

function config(env) {
  if (!settings) {
    const given = JSON.parse(env.GALLERY)
    if (typeof given.link !== 'string' || !/^[A-Za-z0-9]{22,}$/.test(given.link)) {
      throw new Error('The gallery has no link')
    }
    settings = {
      link: given.link,
      shards: Math.max(1, Number(given.shards) || 1),
      password: given.password === true,
    }
  }
  return settings
}

function headers(more = {}) {
  const out = new Headers()
  for (const [name, value] of GALLERY_HEADERS) out.set(name, value)
  for (const [name, value] of Object.entries(more)) out.set(name, value)
  return out
}

function notFound() {
  return new Response('Not found', { status: 404, headers: headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }) })
}

function plain(status, text, more = {}) {
  return new Response(text, { status, headers: headers({ 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store', ...more }) })
}

/** The route file an address is listed in: a hash of it, so they spread evenly. */
async function shardOf(path, shards) {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(path)))
  const n = ((digest[0] << 24) | (digest[1] << 16) | (digest[2] << 8) | digest[3]) >>> 0
  return n % shards
}

async function routeFor(path, env, gallery) {
  const shard = await shardOf(path, gallery.shards)
  let routes = routeFiles.get(shard)
  if (!routes) {
    // Read from the Worker's own assets, never from the visitor's request:
    // the route files are not reachable from outside (see run_worker_first).
    const answer = await env.ASSETS.fetch(new Request(`https://assets.invalid/_keevoro/routes/${shard}.json`))
    if (!answer.ok) return undefined
    routes = await answer.json()
    routeFiles.set(shard, routes)
  }
  return Object.hasOwn(routes, path) ? routes[path] : undefined
}

/** `filename` for a download, and `filename*` for names beyond plain ASCII. */
function attachment(name) {
  const ascii = name.replace(/[^\x20-\x7e]|["\\]/g, '_')
  return `attachment; filename="${ascii}"; filename*=UTF-8''${encodeURIComponent(name)}`
}

async function fromBackup(request, env, gallery, path) {
  let route
  try {
    route = await routeFor(path, env, gallery)
  } catch {
    return notFound()
  }
  if (!Array.isArray(route)) return notFound()
  const [key, type, , name] = route
  const original = typeof name === 'string' && name !== ''
  const head = request.method === 'HEAD'
  const object = head
    ? await env.BACKUP.head(key)
    : await env.BACKUP.get(key, { onlyIf: request.headers, range: request.headers })
  if (!object) return notFound()
  // Public when anyone with the link may see it; private behind a password,
  // so a shared cache on the way never keeps a copy for someone else.
  const cache = `${gallery.password ? 'private' : 'public'}, ${FOREVER}`
  const out = headers({ 'content-type': type, etag: object.httpEtag, 'cache-control': cache, 'accept-ranges': 'bytes' })
  if (original) out.set('content-disposition', attachment(name))
  if (head) {
    out.set('content-length', String(object.size))
    return new Response(null, { status: 200, headers: out })
  }
  if (!('body' in object) || object.body === undefined) {
    // R2 kept the body back because the visitor already has this version.
    return new Response(null, { status: 304, headers: out })
  }
  if (request.headers.has('range') && object.range) {
    const { offset = 0, length, suffix } = object.range
    const start = suffix !== undefined ? object.size - suffix : offset
    const size = suffix !== undefined ? suffix : length ?? object.size - start
    out.set('content-range', `bytes ${start}-${start + size - 1}/${object.size}`)
    out.set('content-length', String(size))
    return new Response(object.body, { status: 206, headers: out })
  }
  out.set('content-length', String(object.size))
  return new Response(object.body, { status: 200, headers: out })
}

// ---- The shared password ----

function fromBase64(text) {
  const plainText = atob(text.replace(/-/g, '+').replace(/_/g, '/'))
  return Uint8Array.from(plainText, (c) => c.charCodeAt(0))
}

function toBase64(bytes) {
  return btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/**
 * Reads the scrambled form Keevoro made:
 * `pbkdf2-sha256$<iterations>$<salt>$<hash>`, salt and hash in base64url.
 */
function readScrambled(text) {
  const parts = String(text ?? '').split('$')
  if (parts.length !== 4 || parts[0] !== 'pbkdf2-sha256') return undefined
  const iterations = Number(parts[1])
  if (!Number.isInteger(iterations) || iterations < 1000 || iterations > 100000) return undefined
  try {
    const salt = fromBase64(parts[2])
    const hash = fromBase64(parts[3])
    if (salt.length < 16 || hash.length !== 32) return undefined
    return { iterations, salt, hash }
  } catch {
    return undefined
  }
}

async function passwordMatches(given, env) {
  const scrambled = readScrambled(env.PASSWORD)
  if (!scrambled) return false
  const key = await crypto.subtle.importKey('raw', new TextEncoder().encode(given), 'PBKDF2', false, ['deriveBits'])
  const bits = await crypto.subtle.deriveBits(
    { name: 'PBKDF2', hash: 'SHA-256', salt: scrambled.salt, iterations: scrambled.iterations },
    key,
    256,
  )
  return crypto.subtle.timingSafeEqual(new Uint8Array(bits), scrambled.hash)
}

/**
 * The key cookies are signed with: made from the Worker's random key and
 * the scrambled password together, so a new password signs everyone out.
 */
async function cookieKey(env) {
  if (!signingKey) {
    const random = await crypto.subtle.importKey('raw', fromBase64(env.COOKIE_KEY), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign'])
    const mixed = await crypto.subtle.sign('HMAC', random, new TextEncoder().encode(`password:${env.PASSWORD}`))
    signingKey = await crypto.subtle.importKey('raw', mixed, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign'])
  }
  return signingKey
}

async function signature(env, gallery, until) {
  const key = await cookieKey(env)
  return new Uint8Array(await crypto.subtle.sign('HMAC', key, new TextEncoder().encode(`${gallery.link}.${until}`)))
}

async function signedIn(request, env, gallery) {
  const cookies = request.headers.get('cookie') ?? ''
  const mine = cookies.split(';').map((c) => c.trim()).find((c) => c.startsWith(`${COOKIE}=`))
  if (!mine) return false
  const [until, given] = mine.slice(COOKIE.length + 1).split('.')
  if (!/^\d{1,12}$/.test(until ?? '') || Number(until) * 1000 < Date.now() || !given) return false
  let bytes
  try {
    bytes = fromBase64(given)
  } catch {
    return false
  }
  const expected = await signature(env, gallery, until)
  return bytes.length === expected.length && crypto.subtle.timingSafeEqual(bytes, expected)
}

function visitor(request) {
  return request.headers.get('cf-connecting-ip') ?? 'unknown'
}

/** True while this address has guessed wrong too often, lately. */
function waiting(who, now) {
  const seen = guesses.get(who)
  if (!seen) return false
  if (now - seen.since > GUESS_WINDOW_SECONDS * 1000) {
    guesses.delete(who)
    return false
  }
  return seen.wrong >= GUESSES
}

function guessedWrong(who, now) {
  const seen = guesses.get(who)
  if (!seen || now - seen.since > GUESS_WINDOW_SECONDS * 1000) guesses.set(who, { since: now, wrong: 1 })
  else seen.wrong += 1
  // Nothing is kept for long, or for many: forget the oldest.
  if (guesses.size > 10000) guesses.delete(guesses.keys().next().value)
}

async function signIn(request, env, gallery) {
  const url = new URL(request.url)
  const origin = request.headers.get('origin')
  if (origin && origin !== url.origin) return plain(403, 'Not from this gallery')
  const who = visitor(request)
  const now = Date.now()
  if (waiting(who, now)) return plain(429, 'Too many tries', { 'retry-after': String(GUESS_WINDOW_SECONDS) })
  const body = await request.text()
  if (body.length === 0 || body.length > 1024 || !(await passwordMatches(body, env))) {
    guessedWrong(who, now)
    return plain(401, 'Not the password')
  }
  guesses.delete(who)
  const until = Math.floor(now / 1000) + SIGNED_IN_SECONDS
  const value = `${until}.${toBase64(await signature(env, gallery, String(until)))}`
  return new Response(null, {
    status: 204,
    headers: headers({
      'cache-control': 'no-store',
      'set-cookie': `${COOKIE}=${value}; Path=/; Max-Age=${SIGNED_IN_SECONDS}; HttpOnly; Secure; SameSite=Lax`,
    }),
  })
}

function askForPassword(request, gallery) {
  const accepts = request.headers.get('accept') ?? ''
  if (request.method === 'GET' && accepts.includes('text/html')) {
    return new Response(SIGN_IN_PAGE.replaceAll('{base}', `/${gallery.link}/`), {
      status: 401,
      headers: headers({ 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }),
    })
  }
  return plain(401, 'Sign in first')
}

// ---- Every request ----

export default {
  async fetch(request, env) {
    const gallery = config(env)
    const url = new URL(request.url)
    const base = `/${gallery.link}`
    if (url.pathname === base) {
      return new Response(null, { status: 308, headers: headers({ location: `${base}/`, 'cache-control': 'no-store' }) })
    }
    if (!url.pathname.startsWith(`${base}/`)) return notFound()
    let path
    try {
      path = decodeURIComponent(url.pathname.slice(base.length + 1))
    } catch {
      return notFound()
    }
    if (path.startsWith('_keevoro/')) return notFound()
    if (gallery.password) {
      if (path === '_signin') return request.method === 'POST' ? signIn(request, env, gallery) : notFound()
      if (path === '_signin.js') return new Response(SIGN_IN_SCRIPT, { headers: headers({ 'content-type': 'text/javascript; charset=utf-8', 'cache-control': 'no-cache' }) })
      if (path === '_signin.css') return new Response(SIGN_IN_STYLE, { headers: headers({ 'content-type': 'text/css; charset=utf-8', 'cache-control': 'no-cache' }) })
    }
    if (request.method !== 'GET' && request.method !== 'HEAD') return plain(405, 'Only looking is allowed here', { allow: 'GET, HEAD' })
    if (gallery.password && !(await signedIn(request, env, gallery))) return askForPassword(request, gallery)
    if (path.startsWith('previews/') || path.startsWith('originals/')) return fromBackup(request, env, gallery, path)
    if (gallery.password) {
      // Signed in: the gallery's own pages and lists, from its assets.
      const answer = await env.ASSETS.fetch(request)
      if (answer.status === 404) return notFound()
      const out = new Response(answer.body, answer)
      for (const [name, value] of GALLERY_HEADERS) out.headers.set(name, value)
      out.headers.set('cache-control', 'private, no-cache')
      return out
    }
    // Anyone with the link: pages and lists are served as assets before
    // the Worker runs, so reaching here means there is nothing at that address.
    return notFound()
  },
}
