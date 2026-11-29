import assert from 'node:assert/strict'
import { test } from 'node:test'

const { chosenSummary, endWords, passwordProblem, pictures, stepWords, whatIsChosen } = await import('./galleryWords.ts')

const spain = { id: 'holidays-spain-2009', title: 'Spain 2009', within: ['Holidays'], photos: 6, videos: 2, notReady: 0, pictures: ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'] }
const card = { id: 'mum-s-card', title: 'Mum’s card', photos: 1, videos: 0, notReady: 3, pictures: ['i'] }

test('a choice is counted the way the summary after publishing says it', () => {
  assert.equal(chosenSummary([spain, card], [], 'link'), 'Nothing is chosen yet, so nothing would be shown.')
  assert.equal(
    chosenSummary([spain, card], [{ collection: spain.id }], 'link'),
    '1 collection, 8 pictures, visible to anyone with the link.',
  )
  assert.equal(
    chosenSummary([spain, card], [{ collection: spain.id, pictures: ['a', 'b', 'zz'] }, { collection: card.id }], 'password'),
    '2 collections, 3 pictures, visible to anyone with the link and the password.',
    'a picture not in the collection is not counted',
  )
  assert.deepEqual(whatIsChosen([spain, card], [{ collection: card.id }, { collection: card.id }, { collection: 'gone' }]), {
    collections: 1,
    shown: 1,
    notReady: 3,
  })
  assert.equal(pictures(48210), '48,210 pictures')
})

test('each step of publishing and how it ended are said plainly', () => {
  const step = { gallery: 'family-photos', step: 'Uploading the gallery’s pages', done: 4, total: 7, finished: false }
  assert.equal(stepWords(step), 'Uploading the gallery’s pages (step 4 of 7)')
  assert.equal(
    stepWords({ ...step, finished: true, done: 7, address: 'https://keevoro-family-photos.family-example.workers.dev/Q7cWm2Lx9pTzR4vNa8bKe3/', shown: 1 }),
    'Published, showing 1 picture.',
  )
  assert.equal(endWords({ ...step, finished: true, stopped: true, problem: 'Stopped, as you asked. Nothing more was changed.' }), 'Stopped, as you asked. The gallery was not published.')
  assert.equal(endWords({ ...step, finished: true, problem: 'Cloudflare couldn’t be reached.' }), 'Cloudflare couldn’t be reached.')
  for (const said of [stepWords(step), endWords({ ...step, finished: true })]) assert.ok(!said.includes('\u2014'))
})

test('a short password is said before it is sent', () => {
  assert.match(passwordProblem('kettle') ?? '', /at least 8 characters/)
  assert.equal(passwordProblem('blue kettle garden'), null)
})
