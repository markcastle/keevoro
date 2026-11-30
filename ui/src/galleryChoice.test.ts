import assert from 'node:assert/strict'
import { test } from 'node:test'

const { BY_HAND_SAID, byHand, cannotChooseWords, chosenOfWords, sameTicks, someOfWords, tickedIn, withTicks } = await import(
  './galleryChoice.ts'
)

const spain = { id: 'holidays-spain-2009', title: 'Spain 2009', photos: 3, videos: 1, notReady: 0, pictures: ['a', 'b', 'c', 'd'] }
const card = { id: 'mum-s-card', title: 'Mum’s card', photos: 1, videos: 0, notReady: 3, pictures: ['i'] }

test('a collection chosen whole has every picture ticked, and one not chosen none', () => {
  assert.deepEqual(tickedIn(spain, [{ collection: spain.id }]), ['a', 'b', 'c', 'd'])
  assert.deepEqual(tickedIn(spain, []), [])
  assert.deepEqual(tickedIn(spain, [{ collection: card.id }]), [])
  // Picked ones, in the collection's order, and only those it still has.
  assert.deepEqual(tickedIn(spain, [{ collection: spain.id, pictures: ['d', 'gone', 'b'] }]), ['b', 'd'])
})

test('ticks become the one way of saying each choice', () => {
  const whole = [{ collection: card.id }, { collection: spain.id }]
  // Some left out: only those, in order, keeping the collection's place.
  assert.deepEqual(withTicks(whole, spain, ['c', 'a']), [{ collection: card.id }, { collection: spain.id, pictures: ['a', 'c'] }])
  // Every one ticked again is the collection whole, so it grows with the backup.
  assert.deepEqual(withTicks([{ collection: spain.id, pictures: ['a'] }], spain, ['a', 'b', 'c', 'd']), [{ collection: spain.id }])
  // None ticked is the collection not chosen.
  assert.deepEqual(withTicks(whole, spain, []), [{ collection: card.id }])
  // Ticked in a collection not chosen yet: added at the end.
  assert.deepEqual(withTicks([{ collection: card.id }], spain, ['b']), [{ collection: card.id }, { collection: spain.id, pictures: ['b'] }])
  assert.deepEqual(withTicks([], spain, []), [])
  // Ids it doesn't have are not kept.
  assert.deepEqual(withTicks([], spain, ['b', 'made-up']), [{ collection: spain.id, pictures: ['b'] }])
})

test('a collection is said to be chosen by hand only while some of it is left out', () => {
  assert.equal(byHand(spain, [{ collection: spain.id }]), false)
  assert.equal(byHand(spain, []), false)
  assert.equal(byHand(spain, [{ collection: spain.id, pictures: ['a'] }]), true)
  assert.equal(byHand(spain, [{ collection: spain.id, pictures: ['a', 'b', 'c', 'd'] }]), false)
})

test('the same ticks in any order are the same', () => {
  assert.equal(sameTicks(['a', 'b'], ['b', 'a']), true)
  assert.equal(sameTicks(['a'], ['a', 'b']), false)
  assert.equal(sameTicks([], []), true)
})

test('the counts are said in plain words', () => {
  assert.equal(someOfWords(18, 20), '18 of 20 pictures')
  assert.equal(someOfWords(0, 1), '0 of 1 picture')
  assert.equal(someOfWords(1180, 1240), '1,180 of 1,240 pictures')
  assert.equal(chosenOfWords(18, 20), '18 of 20 chosen')
  assert.equal(
    cannotChooseWords(1),
    '1 picture here has no preview in your bucket yet, so it can’t be chosen. Back up again to send its preview.',
  )
  assert.match(cannotChooseWords(3), /^3 pictures here have no preview in your bucket yet, so they can’t be chosen\./)
  for (const said of [BY_HAND_SAID, cannotChooseWords(1), cannotChooseWords(3)]) assert.ok(!said.includes('\u2014'))
})
