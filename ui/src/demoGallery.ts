// The stand-in for a backup's gallery, for the demo and the screen tests.
// Everything is made up; nothing here reaches Cloudflare or anywhere else.
//
// It answers as keevoro_api::galleries does. The cases, chosen with
// `?gallery=` and any of these, joined by commas:
//
// - (nothing)   a backup to Cloudflare R2 that suits: "Family photos" with
//               four collections (one of 124 pictures, to scroll), three pictures in Mum's card with no
//               previews in the bucket yet, and no Cloudflare token saved
// - `folder`    a backup that goes to a folder, so a gallery doesn't suit
// - `token`     the Cloudflare token is saved already
// - `published` a gallery is up already, at a made-up workers.dev address
// - `refused`   publishing ends with Cloudflare refusing the token
// - `noname`    publishing ends with Cloudflare refusing the workers.dev name
// - `offline`   publishing ends with Cloudflare out of reach, and taking
//               a gallery down fails, before a reset too, until a test calls
//               `window.keevoroGalleryOnline()`
// - `slow`      each step takes longer, so Stop can be pressed
// - `grown`     with `published`: a backup since has added 12 pictures to
//               Spain 2009, which the gallery up doesn't show yet

import type {
  ChosenCollection,
  GalleriesOnReset,
  GalleryCollection,
  GalleryEvent,
  GalleryLook,
  GalleryPicture,
  GalleryPictures,
  GalleryTemplate,
  LiveGallery,
  PluginView,
  PublishedGallery,
  PublishGalleryRequest,
} from './backend'
import { collections as collectionsWords, pictures, whoWords } from './galleryWords'

const ADDRESS = 'https://keevoro-family-photos.family-example.workers.dev/Q7cWm2Lx9pTzR4vNa8bKe3/'
const PLAIN = 'com.keevoro.template.plain'
const CLOUDFLARE = 'com.keevoro.publisher.cloudflare-gallery'

/** A drawn stand-in for Plain's preview picture. */
const PREVIEW =
  'data:image/svg+xml;utf8,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#f4f1ec"/>' +
      [0, 1, 2, 3].map((i) => `<rect x="${16 + i * 76}" y="40" width="64" height="64" rx="6" fill="#9db4c0"/>`).join('') +
      [0, 1, 2, 3].map((i) => `<rect x="${16 + i * 76}" y="116" width="64" height="64" rx="6" fill="#c2b8a3"/>`).join('') +
      '</svg>',
  )

const STEPS = [
  'Getting the Cloudflare gallery ready',
  'Checking your Cloudflare account',
  'Finding your backup’s bucket',
  'Preparing the gallery’s pages',
  'Uploading the gallery’s pages',
  'Putting the gallery’s Worker in place',
  'Switching on its address',
]

const ids = (prefix: string, count: number) => Array.from({ length: count }, (_, i) => `${prefix}${i.toString(16).padStart(2, '0')}`)

const ALL_COLLECTIONS: GalleryCollection[] = [
  { id: 'holidays-spain-2009', title: 'Spain 2009', within: ['Holidays'], photos: 6, videos: 2, notReady: 0, pictures: ids('9f2c4be1a07d33', 8) },
  { id: 'mum-s-card', title: 'Mum’s card', photos: 1, videos: 0, notReady: 3, pictures: ids('b7d1e40c5a9f62', 1) },
  { id: 'holidays-cornwall', title: 'Cornwall', within: ['Holidays'], photos: 12, videos: 0, notReady: 0, pictures: ids('c3e5f70a1b2d44', 12) },
  // Big enough to scroll, so choosing among many is tried too.
  { id: 'garden-2015', title: 'Garden 2015', photos: 118, videos: 6, notReady: 0, pictures: ids('d4a6b8c0e2f135', 124) },
]

/** The pictures with no preview in the bucket yet, by collection: listed when choosing, never offered. */
const NOT_READY: Record<string, string[]> = { 'mum-s-card': ids('b7d1e40c5a9f62f', 3) }

/** Each collection's first file number, and which of its pictures are videos. */
const NAMING: Record<string, { first: number; video: (at: number) => boolean }> = {
  'holidays-spain-2009': { first: 48, video: (at) => at === 2 || at === 5 },
  'mum-s-card': { first: 300, video: () => false },
  'holidays-cornwall': { first: 201, video: () => false },
  'garden-2015': { first: 1001, video: (at) => at % 20 === 7 },
}

/** What `gallery.pictures` lists for a collection: each one's id, a made-up file name, and whether it is a video or ready. */
function picturesOf(collection: GalleryCollection): GalleryPicture[] {
  const naming = NAMING[collection.id] ?? { first: 1, video: () => false }
  const all = [...collection.pictures.map((id) => ({ id, ready: true })), ...(NOT_READY[collection.id] ?? []).map((id) => ({ id, ready: false }))]
  return all.map(({ id, ready }, at) => {
    const video = naming.video(at)
    const number = String(naming.first + at).padStart(4, '0')
    return { id, name: video ? `MVI_${number}.mov` : `IMG_${number}.jpg`, video, ready }
  })
}

/**
 * The stand-in for a backup's gallery. `draw` gives each picture a drawn
 * stand-in for its small picture, by the same id `preview` is asked for,
 * as the real window asks Keevoro for a picture by the gallery's own id.
 */
export function demoGallery(search: string, draw: (id: string, video: boolean) => void = () => {}) {
  const asked = new Set((new URLSearchParams(search).get('gallery') ?? '').split(',').filter(Boolean))
  // Twelve more photos in Spain 2009 than the gallery up was published with.
  const COLLECTIONS = asked.has('grown')
    ? ALL_COLLECTIONS.map((c) => (c.id === 'holidays-spain-2009' ? { ...c, photos: 18, pictures: ids('9f2c4be1a07d33', 20) } : c))
    : ALL_COLLECTIONS
  for (const collection of COLLECTIONS) for (const p of picturesOf(collection)) draw(p.id, p.video)
  const later = (ms: number) => new Promise((done) => setTimeout(done, ms))
  const listeners = new Set<(event: GalleryEvent) => void>()
  const say = (event: GalleryEvent) => listeners.forEach((l) => l(event))
  let tokenSaved = asked.has('token') || asked.has('published')
  let running = false
  let stopAsked = false
  let jobs = 900_001
  let published: PublishedGallery | undefined = asked.has('published')
    ? {
        gallery: 'family-photos',
        title: 'Family photos',
        template: PLAIN,
        templateSettings: { accent: 'Green' },
        chosen: [{ collection: 'holidays-spain-2009' }],
        who: 'link',
        originals: false,
        live: true,
        address: ADDRESS,
        publishedAt: 1795946400,
        shown: 8,
        said: `1 collection, 8 pictures, ${whoWords('link')}.`,
      }
    : undefined
  // Whether a password has been set; the stand-in, like Keevoro, never keeps it.
  let password = false
  // Out of reach until a test says otherwise.
  let offline = asked.has('offline')
  ;(window as unknown as { keevoroGalleryOnline: () => void }).keevoroGalleryOnline = () => {
    offline = false
  }
  const unreachable = 'Cloudflare couldn’t be reached. Check this computer is online, then try again.'

  /** The galleries up, as Keevoro keeps them, for Reset: asks Cloudflare nothing. */
  const live = (): LiveGallery[] =>
    published?.live && published.address
      ? [
          {
            backup: published.title,
            gallery: published.gallery,
            address: published.address,
            worker: `keevoro-${published.gallery}`,
            said: `Your gallery for ${published.title} is still up at ${published.address}`,
            byHand: `If you leave it up, anyone with the link can still see it. To take it down yourself later, delete the Worker named keevoro-${published.gallery} in Cloudflare’s dashboard, under Workers & Pages.`,
          },
        ]
      : []

  const suits = !asked.has('folder')
  const look = (): GalleryLook => ({
    suits,
    ...(suits
      ? { destination: 'the Cloudflare R2 bucket family-photos-backup' }
      : { notSuited: 'Galleries need a backup to Cloudflare R2 for now. This backup goes to the folder D:\\Backups.' }),
    previews: true,
    tokenSaved,
    collections: suits ? COLLECTIONS.map((c) => ({ ...c, pictures: [...c.pictures] })) : [],
    notReady: suits ? 3 : 0,
    ...(suits
      ? { notReadySaid: '3 pictures in your backup have no previews in the bucket yet, so a gallery can’t show them yet. Back up again to send them.' }
      : {}),
    notSent: 0,
    cost: suits
      ? [
          'Cloudflare does not charge for sending your pictures to visitors.',
          'With a Worker in front of your private bucket on Cloudflare’s free plan, a gallery cannot run up a bill: if it gets very busy it pauses until the next day.',
          'The gallery adds nothing to what you store: it shows the previews already in your backup.',
          'What Cloudflare may charge for is storage beyond its free 10 GB, and reads beyond its free 10 million a month.',
          'This backup already uses about 312.4 GB, so you are already past Cloudflare’s free storage.',
        ]
      : [],
    pricing: 'https://developers.cloudflare.com/r2/pricing/',
    backupBytes: suits ? 335_438_323_302 : 0,
    template: PLAIN,
    ...(published ? { published: { ...published } } : {}),
  })

  const plugins = (): PluginView[] => [
    {
      id: CLOUDFLARE,
      name: 'Cloudflare gallery',
      purpose: 'Shows pictures you choose from a backup in Cloudflare R2 at a private address, with nothing else reachable.',
      version: '1.0.0',
      kind: 'component',
      interface: 'publisher@1',
      author: 'Keevoro',
      mark: 'Built in',
      sandboxed: true,
      hosts: ['api.cloudflare.com'],
      keys: [{ name: 'token', label: 'Cloudflare API token', saved: tokenSaved }],
    },
    {
      id: PLAIN,
      name: 'Plain',
      purpose: 'A calm grid of your pictures, collection by collection, with a viewer that fills the screen.',
      version: '1.0.0',
      kind: 'pack',
      interface: 'template@1',
      author: 'Keevoro',
      mark: 'Built in',
      sandboxed: true,
      hosts: [],
      keys: [],
    },
  ]

  const templates = (): GalleryTemplate[] => [
    {
      id: PLAIN,
      name: 'Plain',
      purpose: 'A calm grid of your pictures, collection by collection, with a viewer that fills the screen.',
      version: '1.0.0',
      mark: 'Built in',
      settings: [
        { name: 'accent', label: 'Accent colour', kind: 'choice', choices: ['Blue', 'Green', 'Orange', 'Pink', 'Purple', 'Graphite'], default: 'Blue' },
        { name: 'columns', label: 'Pictures across', kind: 'choice', choices: ['Fewer', 'Standard', 'More'], default: 'Standard' },
        { name: 'names', label: 'Show file names', kind: 'switch', default: false },
      ],
      preview: PREVIEW,
    },
  ]

  /** What a request comes to, checked as Keevoro checks it, or why not. */
  const checked = (request: PublishGalleryRequest) => {
    if (!suits) throw new Error('Galleries need a backup to Cloudflare R2 for now. This backup goes to the folder D:\\Backups.')
    if (!tokenSaved)
      throw new Error('Keevoro needs your Cloudflare API token first, a key of its own beside the R2 keys. Add it with the gallery’s key, then publish.')
    const chosen: ChosenCollection[] = request.chosen ?? published?.chosen ?? []
    if (chosen.length === 0) throw new Error('Choose at least one collection to show. Nothing is shown unless you choose it.')
    let ready = 0
    let unready = 0
    for (const choice of chosen) {
      const collection = COLLECTIONS.find((c) => c.id === choice.collection)
      if (!collection) throw new Error(`This backup has no collection "${choice.collection}" in its bucket. look_at_gallery lists those it has.`)
      if (choice.pictures) ready += choice.pictures.filter((id) => collection.pictures.includes(id)).length
      else {
        ready += collection.photos + collection.videos
        unready += collection.notReady
      }
    }
    const who = request.who ?? (request.password !== undefined ? 'password' : (published?.who ?? 'link'))
    if (who === 'password' && request.password === undefined && !password)
      throw new Error('Give the gallery a password, at least 8 characters long.')
    if (request.password !== undefined && [...request.password].length < 8)
      throw new Error('A gallery’s password needs at least 8 characters. A few ordinary words together are easy to share and hard to guess.')
    if (unready > 0 && !request.leaveOutUnready)
      throw new Error(
        `${unready.toLocaleString('en-GB')} of the pictures you chose ${unready === 1 ? 'has' : 'have'} no previews in the bucket, so ${unready === 1 ? 'it' : 'they'} can’t be shown. Back up again to send them. Or publish without ${unready === 1 ? 'it' : 'them'} and the other ${pictures(ready)} go up.`,
      )
    return { chosen, ready, who }
  }

  const ending = (): Pick<GalleryEvent, 'problem' | 'problemKind' | 'problemAbout'> | null => {
    if (asked.has('refused'))
      return {
        problem:
          'Cloudflare refused your API token when Keevoro tried to look up your workers.dev name. Check the token is right, was made for this account, and has the "Account: Workers Scripts: Edit" permission.',
        problemKind: 'refused',
        problemAbout: 'token',
      }
    if (asked.has('noname'))
      return {
        problem:
          'Cloudflare wouldn’t give your account the workers.dev name "family-example": another account may have it. Choose another name and publish again.',
        problemKind: 'refused',
      }
    if (offline) return { problem: 'Cloudflare couldn’t be reached. Check this computer is online, then publish again.', problemKind: 'unreachable' }
    return null
  }

  /** Before a reset: refused while a gallery is up and nothing was said, or each taken down first. */
  const beforeReset = async (galleries?: GalleriesOnReset) => {
    const up = live()
    if (up.length === 0 || galleries === 'leaveUp') return
    if (!galleries)
      throw new Error(
        `${up.map((g) => `${g.said}.`).join(' ')} After a reset, Keevoro will no longer be able to take it down for you. Say whether to take it down first, or to reset and leave it up.`,
      )
    await later(asked.has('slow') ? 1500 : 600)
    if (offline) throw new Error(`Keevoro couldn’t take down your gallery for ${up[0].backup}, so nothing was reset. ${unreachable}`)
  }

  /** A reset forgets every gallery, and the token, as on first install. */
  const forgetAll = () => {
    published = undefined
    password = false
    tokenSaved = false
  }

  return {
    beforeReset,
    forgetAll,
    liveGalleries: async () => live(),
    plugins: async () => plugins(),
    galleryTemplates: async () => templates(),
    galleryLook: async () => look(),
    async galleryPictures(collection: string): Promise<GalleryPictures> {
      if (!suits) throw new Error('Galleries need a backup to Cloudflare R2 for now. This backup goes to the folder D:\\Backups.')
      const found = COLLECTIONS.find((c) => c.id === collection)
      if (!found) throw new Error(`This backup has no collection "${collection}" in its bucket. look_at_gallery lists those it has.`)
      if (asked.has('slow')) await later(800)
      return { collection: found.id, title: found.title, pictures: picturesOf(found) }
    },
    async saveGalleryKey(change: { token?: string; forget?: boolean }) {
      if (change.forget) {
        tokenSaved = false
        return { saved: false }
      }
      const token = (change.token ?? '').trim()
      if (!token) throw new Error('Give the Cloudflare API token to keep. It is made in Cloudflare’s dashboard, under My Profile, API Tokens.')
      if (/\s/.test(token))
        throw new Error('That doesn’t look like a Cloudflare API token: a token is one long run of letters, numbers and a few signs, with no spaces.')
      tokenSaved = true
      return { saved: true }
    },
    async publishGallery(request: PublishGalleryRequest) {
      if (running) throw new Error('Keevoro is already publishing this backup’s gallery. Let that finish first.')
      // What was asked, for the screen tests to read back.
      const heard = window as unknown as { keevoroGalleryAsked?: PublishGalleryRequest[] }
      heard.keevoroGalleryAsked = [...(heard.keevoroGalleryAsked ?? []), JSON.parse(JSON.stringify(request))]
      const { chosen, ready, who } = checked(request)
      running = true
      stopAsked = false
      const id = jobs++
      const step = asked.has('slow') ? 1500 : 350
      const total = STEPS.length
      // The choices are kept however it ends.
      const before = published
      const kept: PublishedGallery = {
        gallery: 'family-photos',
        title: request.title ?? before?.title ?? 'Family photos',
        template: request.template ?? before?.template ?? PLAIN,
        templateSettings: request.templateSettings ?? before?.templateSettings ?? {},
        chosen,
        who,
        originals: request.originals ?? before?.originals ?? false,
        live: before?.live ?? false,
        ...(before?.address ? { address: before.address } : {}),
        ...(before?.publishedAt ? { publishedAt: before.publishedAt } : {}),
        shown: before?.shown ?? 0,
        said: '',
      }
      void (async () => {
        const fails = ending()
        for (let done = 0; done < total; done++) {
          say({ gallery: 'family-photos', step: STEPS[done], done, total, finished: false })
          await later(step)
          if (stopAsked) {
            running = false
            published = { ...kept, said: `${collectionsWords(chosen.length)}, ${pictures(kept.shown)}, ${whoWords(who)}.` }
            say({ gallery: 'family-photos', step: 'Stopped', done: 0, total, finished: true, stopped: true, problem: 'Stopped, as you asked. Nothing more was changed.' })
            return
          }
          if (fails && done === 1) {
            running = false
            published = { ...kept, said: `${collectionsWords(chosen.length)}, ${pictures(kept.shown)}, ${whoWords(who)}.` }
            say({ gallery: 'family-photos', step: 'Not published', done: 0, total, finished: true, ...fails })
            return
          }
        }
        running = false
        if (request.password !== undefined) password = true
        published = {
          ...kept,
          live: true,
          address: ADDRESS,
          publishedAt: Math.floor(Date.now() / 1000),
          shown: ready,
          said: `${collectionsWords(chosen.length)}, ${pictures(ready)}, ${whoWords(who)}.`,
        }
        delete published.takenDownAt
        say({ gallery: 'family-photos', step: 'Published', done: total, total, finished: true, address: ADDRESS, shown: ready })
      })()
      return { id, job: 'publish', op: 'gallery.publish' }
    },
    async stopPublishing() {
      if (running) stopAsked = true
    },
    onGallery(listener: (event: GalleryEvent) => void) {
      listeners.add(listener)
      return () => void listeners.delete(listener)
    },
    async galleryStatus() {
      if (!published) return { live: false, said: 'This backup has no gallery. Nothing has been published from it.' }
      if (offline) throw new Error('Cloudflare couldn’t be reached. Check this computer is online, then ask again.')
      return published.live && published.address
        ? { live: true, address: published.address, said: `The gallery is up, at ${published.address}` }
        : { live: false, said: 'The gallery isn’t up. Publish it to put it up again with the same choices.' }
    },
    async takeDownGallery() {
      if (!published) throw new Error('This backup has no gallery to take down.')
      if (offline) throw new Error(unreachable)
      await later(asked.has('slow') ? 1500 : 300)
      const { address: _gone, ...rest } = published
      void _gone
      published = { ...rest, live: false, takenDownAt: Math.floor(Date.now() / 1000) }
      return {
        said: [
          'The gallery is down: its address no longer shows anything.',
          'Your backup was not touched: every original and preview is still in your bucket.',
          'Your choices are kept, so publishing again puts the same gallery back at the same address.',
        ],
      }
    },
  }
}
