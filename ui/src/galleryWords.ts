// The words for a backup's gallery that the screens put together
// themselves: what a choice comes to before it is published, a step of
// publishing, and how publishing ended. Pure, so they are tested by
// themselves (galleryWords.test.ts). The sentences Keevoro itself says
// (why a backup doesn't suit, what isn't ready, what it may cost) come
// from `gallery.look` as they are and are not made here.

import type { ChosenCollection, GalleryCollection, GalleryEvent, PublishedGallery } from './backend'

const n = (count: number) => count.toLocaleString('en-GB')

/** "1 picture", "412 pictures". */
export function pictures(count: number): string {
  return `${n(count)} ${count === 1 ? 'picture' : 'pictures'}`
}

/** "1 collection", "3 collections". */
export function collections(count: number): string {
  return `${n(count)} ${count === 1 ? 'collection' : 'collections'}`
}

/** Who can see a gallery, as the summary ends. */
export function whoWords(who: 'link' | 'password'): string {
  return who === 'password' ? 'visible to anyone with the link and the password' : 'visible to anyone with the link'
}

/** What a choice comes to: how many collections and pictures it shows, and how many chosen pictures can't be shown yet. */
export function whatIsChosen(all: GalleryCollection[], chosen: ChosenCollection[]) {
  let shown = 0
  let notReady = 0
  let counted = 0
  const seen = new Set<string>()
  for (const choice of chosen) {
    const collection = all.find((c) => c.id === choice.collection)
    if (!collection || seen.has(collection.id)) continue
    seen.add(collection.id)
    counted += 1
    if (choice.pictures) {
      shown += choice.pictures.filter((id) => collection.pictures.includes(id)).length
    } else {
      shown += collection.photos + collection.videos
      notReady += collection.notReady
    }
  }
  return { collections: counted, shown, notReady }
}

/** The summary before publishing, in the same words as afterwards: "3 collections, 412 pictures, visible to anyone with the link." Publishing nothing is the starting point. */
export function chosenSummary(all: GalleryCollection[], chosen: ChosenCollection[], who: 'link' | 'password'): string {
  const { collections: c, shown } = whatIsChosen(all, chosen)
  if (c === 0) return 'Nothing is chosen yet, so nothing would be shown.'
  return `${collections(c)}, ${pictures(shown)}, ${whoWords(who)}.`
}

/**
 * A step of publishing, for a line under the Stop button: "Uploading the
 * gallery's pages (step 5 of 7)". `done` counts the steps finished, so the
 * one under way is the next.
 */
export function stepWords(event: GalleryEvent): string {
  if (event.finished) return endWords(event)
  return `${event.step} (step ${Math.min(event.done + 1, event.total)} of ${event.total})`
}

/** How publishing ended, in a sentence. */
export function endWords(event: GalleryEvent): string {
  if (event.address) return `Published, showing ${pictures(event.shown ?? 0)}.`
  if (event.stopped) return 'Stopped, as you asked. The gallery was not published.'
  return event.problem ?? 'The gallery was not published.'
}

/** A short password is refused by Keevoro; the form can say so before asking. */
export const SHORTEST_PASSWORD = 8

export function passwordProblem(password: string): string | null {
  if ([...password].length >= SHORTEST_PASSWORD) return null
  return `A gallery’s password needs at least ${SHORTEST_PASSWORD} characters. A few ordinary words together are easy to share and hard to guess.`
}

/** What a collection holds that a gallery can show: "240 photos, 1 video". */
export function countsWords(photos: number, videos: number): string {
  const parts = [
    photos > 0 ? `${n(photos)} ${photos === 1 ? 'photo' : 'photos'}` : null,
    videos > 0 ? `${n(videos)} ${videos === 1 ? 'video' : 'videos'}` : null,
  ].filter(Boolean)
  return parts.length > 0 ? parts.join(', ') : 'Nothing with a preview yet'
}

/** Said on a collection's row: "3 pictures have no preview yet and would be left out". */
export function notReadyWords(count: number): string {
  return `${pictures(count)} ${count === 1 ? 'has' : 'have'} no preview yet and would be left out`
}

/** The Publish button's words: what pressing it will do. */
export function publishLabel(shown: number, live: boolean, changed: boolean): string {
  if (live && changed) return 'Publish changes'
  return shown > 0 ? `Publish ${pictures(shown)}` : 'Publish'
}

/** What the screen has chosen, in the shape a published gallery keeps it, with any new password typed. */
export type GalleryChoices = {
  chosen: ChosenCollection[]
  title: string
  template: string
  templateSettings: Record<string, string | boolean>
  who: 'link' | 'password'
  /** A new password, typed now; empty for none. */
  password: string
  originals: boolean
}

const chosenKey = (chosen: ChosenCollection[]) =>
  chosen
    .map((c) => `${c.collection}:${c.pictures ? [...c.pictures].sort().join(',') : '*'}`)
    .sort()
    .join('|')

const sameSettings = (a: Record<string, string | boolean>, b: Record<string, string | boolean>) => {
  const names = new Set([...Object.keys(a), ...Object.keys(b)])
  return [...names].every((name) => a[name] === b[name])
}

/** Whether pressing Publish now would change the gallery that is up. */
export function choicesDiffer(published: PublishedGallery, now: GalleryChoices): boolean {
  return (
    chosenKey(published.chosen) !== chosenKey(now.chosen) ||
    published.title !== now.title.trim() ||
    published.template !== now.template ||
    !sameSettings(published.templateSettings, now.templateSettings) ||
    published.who !== now.who ||
    published.originals !== now.originals ||
    (now.who === 'password' && now.password !== '')
  )
}

/**
 * How many pictures the backup has added to the collections a live gallery
 * shows whole since it was published: what they hold now, less what went
 * up. Collections chosen picture by picture never grow by themselves.
 */
export function newSince(all: GalleryCollection[], published: PublishedGallery): number {
  if (!published.live) return 0
  let now = 0
  for (const choice of published.chosen) {
    const collection = all.find((c) => c.id === choice.collection)
    if (!collection) continue
    now += choice.pictures ? choice.pictures.filter((id) => collection.pictures.includes(id)).length : collection.photos + collection.videos
  }
  return Math.max(0, now - published.shown)
}

/** "12 new pictures are not in your gallery yet." */
export function newSinceWords(count: number): string {
  return `${n(count)} new ${count === 1 ? 'picture is' : 'pictures are'} not in your gallery yet.`
}

/** Why Publish can't be pressed yet, in the order the page asks; null when it can. */
export function whyNotYet(form: {
  tokenSaved: boolean
  /** Collections chosen. */
  chosen: number
  /** Pictures they would show. */
  shown: number
  /** Chosen pictures with no preview yet. */
  unready: number
  leaveOut: boolean
  title: string
  who: 'link' | 'password'
  password: string
  /** A password was set when it was last published, and still holds. */
  passwordSet: boolean
}): string | null {
  if (form.chosen === 0) return 'Choose at least one collection to show.'
  if (form.shown === 0) return 'None of the pictures you chose has a preview yet. Back up again to send them.'
  if (form.unready > 0 && !form.leaveOut) return 'Tick “Publish without them for now” above, or back up again first.'
  if (form.title.trim() === '') return 'Give the gallery a title.'
  if (form.who === 'password') {
    if (form.password === '' && !form.passwordSet) return 'Type a password for visitors.'
    if (form.password !== '' && passwordProblem(form.password)) return `The password needs at least ${SHORTEST_PASSWORD} characters.`
  }
  if (!form.tokenSaved) return 'Save your Cloudflare API token first.'
  return null
}

/** The step publishing starts uploading at, and the one it puts the Worker in place at, counted as `done` counts. */
const UPLOADING = 4
const WORKER = 5

/**
 * What a publish that was stopped or failed left behind, a sentence each:
 * whether anyone can see anything, and that the backup was not touched.
 * `wasLive` is whether a gallery was up before; `furthest` is the most
 * steps it had finished.
 */
export function leftAsItWas(wasLive: boolean, furthest: number): string[] {
  const made = wasLive
    ? furthest >= WORKER
      ? 'Your gallery is still up, though it may show some of your changes; publishing again finishes the job.'
      : 'Your gallery is still up, as it was.'
    : furthest >= UPLOADING
      ? 'Nobody can see a gallery yet. Some of its pages may already be in your Cloudflare account, out of sight; publishing again finishes the job.'
      : 'Nothing was made in your Cloudflare account.'
  return [made, 'Your backup was not touched.']
}
