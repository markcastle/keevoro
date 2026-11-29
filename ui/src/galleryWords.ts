// The words for a backup's gallery that the screens put together
// themselves: what a choice comes to before it is published, a step of
// publishing, and how publishing ended. Pure, so they are tested by
// themselves (galleryWords.test.ts). The sentences Keevoro itself says
// (why a backup doesn't suit, what isn't ready, what it may cost) come
// from `gallery.look` as they are and are not made here.

import type { ChosenCollection, GalleryCollection, GalleryEvent } from './backend'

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

/** A step of publishing, for a line under the Stop button: "Uploading the gallery's pages (step 4 of 7)". */
export function stepWords(event: GalleryEvent): string {
  if (event.finished) return endWords(event)
  return `${event.step} (step ${event.done} of ${event.total})`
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
