// Choosing single pictures inside a collection for a gallery: which are
// ticked, what a set of ticks comes to as a choice publishing takes, and
// the counts said beside them. Pure, so they are tested by themselves
// (galleryChoice.test.ts).
//
// A collection is chosen whole (`{ collection }`), which shows every
// picture it has and any a later backup adds, or picture by picture
// (`{ collection, pictures }`), which shows only those. Ticking every
// picture is choosing it whole again, and unticking every one is not
// choosing it at all, so there is only ever one way to say each choice.

import type { ChosenCollection, GalleryCollection } from './backend'

const n = (count: number) => count.toLocaleString('en-GB')

/** How a collection is chosen now, if it is. */
const choiceOf = (collection: GalleryCollection, chosen: ChosenCollection[]) =>
  chosen.find((c) => c.collection === collection.id)

/** The pictures ticked in a collection: every one it can show when chosen whole, none when not chosen, in its own order. */
export function tickedIn(collection: GalleryCollection, chosen: ChosenCollection[]): string[] {
  const choice = choiceOf(collection, chosen)
  if (!choice) return []
  if (!choice.pictures) return [...collection.pictures]
  const picked = new Set(choice.pictures)
  return collection.pictures.filter((id) => picked.has(id))
}

/** Whether a collection is chosen picture by picture, with some left out. */
export function byHand(collection: GalleryCollection, chosen: ChosenCollection[]): boolean {
  const choice = choiceOf(collection, chosen)
  return !!choice?.pictures && tickedIn(collection, chosen).length < collection.pictures.length
}

/**
 * The choice with a collection's ticks put in: every picture ticked is the
 * collection whole, none is the collection not chosen, and anything
 * between is those pictures, in the collection's order. The collection
 * keeps its place among the others.
 */
export function withTicks(chosen: ChosenCollection[], collection: GalleryCollection, ticked: Iterable<string>): ChosenCollection[] {
  const picked = new Set(ticked)
  const pictures = collection.pictures.filter((id) => picked.has(id))
  const next: ChosenCollection | null =
    pictures.length === 0
      ? null
      : pictures.length === collection.pictures.length
        ? { collection: collection.id }
        : { collection: collection.id, pictures }
  const at = chosen.findIndex((c) => c.collection === collection.id)
  if (at < 0) return next ? [...chosen, next] : chosen
  return next ? chosen.map((c, i) => (i === at ? next : c)) : chosen.filter((_, i) => i !== at)
}

/** Whether two sets of ticks are the same. */
export function sameTicks(a: Iterable<string>, b: Iterable<string>): boolean {
  const first = new Set(a)
  const second = new Set(b)
  return first.size === second.size && [...first].every((id) => second.has(id))
}

/** A collection's row, once some of it is left out: "18 of 20 pictures". */
export function someOfWords(ticked: number, total: number): string {
  return `${n(ticked)} of ${n(total)} ${total === 1 ? 'picture' : 'pictures'}`
}

/** The count while choosing: "18 of 20 chosen". */
export function chosenOfWords(ticked: number, total: number): string {
  return `${n(ticked)} of ${n(total)} chosen`
}

/** Said of pictures with no preview yet while choosing: they can't be ticked, and why. */
export function cannotChooseWords(count: number): string {
  return count === 1
    ? '1 picture here has no preview in your bucket yet, so it can’t be chosen. Back up again to send its preview.'
    : `${n(count)} pictures here have no preview in your bucket yet, so they can’t be chosen. Back up again to send their previews.`
}

/** Said of a collection chosen picture by picture: a backup's new pictures in it are not added by themselves. */
export const BY_HAND_SAID = 'Chosen one by one, so new pictures a backup adds here aren’t added by themselves.'
