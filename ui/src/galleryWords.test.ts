import assert from 'node:assert/strict'
import { test } from 'node:test'

const {
  chosenSummary,
  choicesDiffer,
  countsWords,
  endWords,
  leftAsItWas,
  newSince,
  newSinceWords,
  notReadyWords,
  passwordProblem,
  pictures,
  publishLabel,
  stepWords,
  whatIsChosen,
  whyNotYet,
} = await import('./galleryWords.ts')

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
  // Four steps are done, so the one under way is the fifth.
  assert.equal(stepWords(step), 'Uploading the gallery’s pages (step 5 of 7)')
  assert.equal(stepWords({ ...step, done: 0 }), 'Uploading the gallery’s pages (step 1 of 7)')
  assert.equal(stepWords({ ...step, done: 7 }), 'Uploading the gallery’s pages (step 7 of 7)', 'never past the last')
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

test('a collection says what it holds, and what of it is not ready, in words', () => {
  assert.equal(countsWords(240, 1), '240 photos, 1 video')
  assert.equal(countsWords(1, 0), '1 photo')
  assert.equal(countsWords(0, 2), '2 videos')
  assert.equal(countsWords(0, 0), 'Nothing with a preview yet')
  assert.equal(notReadyWords(3), '3 pictures have no preview yet and would be left out')
  assert.equal(notReadyWords(1), '1 picture has no preview yet and would be left out')
})

const live = {
  gallery: 'family-photos',
  title: 'Family photos',
  template: 'com.keevoro.template.plain',
  templateSettings: { accent: 'Green' },
  chosen: [{ collection: spain.id }],
  who: 'link',
  originals: false,
  live: true,
  address: 'https://keevoro-family-photos.family-example.workers.dev/Q7cWm2Lx9pTzR4vNa8bKe3/',
  publishedAt: 1795946400,
  shown: 8,
  said: '1 collection, 8 pictures, visible to anyone with the link.',
}
const same = {
  chosen: [{ collection: spain.id }],
  title: 'Family photos',
  template: 'com.keevoro.template.plain',
  templateSettings: { accent: 'Green' },
  who: 'link',
  password: '',
  originals: false,
}

test('the button says what pressing it does', () => {
  assert.equal(publishLabel(412, false, false), 'Publish 412 pictures')
  assert.equal(publishLabel(1, false, false), 'Publish 1 picture')
  assert.equal(publishLabel(8, true, true), 'Publish changes')
  assert.equal(publishLabel(0, false, false), 'Publish', 'never “Publish 0 pictures”')
})

test('what is live is told apart from what is on the screen', () => {
  assert.equal(choicesDiffer(live, same), false)
  assert.equal(choicesDiffer(live, { ...same, title: 'Family photos 2009' }), true)
  assert.equal(choicesDiffer(live, { ...same, chosen: [{ collection: spain.id }, { collection: card.id }] }), true)
  assert.equal(choicesDiffer(live, { ...same, chosen: [{ collection: card.id }] }), true)
  assert.equal(choicesDiffer(live, { ...same, templateSettings: { accent: 'Blue' } }), true)
  assert.equal(choicesDiffer(live, { ...same, originals: true }), true)
  assert.equal(choicesDiffer(live, { ...same, who: 'password', password: 'blue kettle garden' }), true)
  // A setting at its default and one not kept at all are the same choice.
  assert.equal(choicesDiffer({ ...live, templateSettings: {} }, { ...same, templateSettings: {} }), false)
  // A new password is a change even when who can see it is not.
  const behind = { ...live, who: 'password' }
  assert.equal(choicesDiffer(behind, { ...same, who: 'password' }), false)
  assert.equal(choicesDiffer(behind, { ...same, who: 'password', password: 'green teapot hill' }), true)
})

test('pictures added since the last publish are counted only for whole collections that are up', () => {
  const grown = { ...spain, photos: 18 }
  assert.equal(newSince([grown, card], live), 12)
  assert.equal(newSinceWords(12), '12 new pictures are not in your gallery yet.')
  assert.equal(newSinceWords(1), '1 new picture is not in your gallery yet.')
  assert.equal(newSince([spain, card], live), 0)
  assert.equal(newSince([grown, card], { ...live, live: false }), 0, 'nothing is up to fall behind')
  assert.equal(newSince([grown], { ...live, chosen: [{ collection: spain.id, pictures: ['a', 'b'] }], shown: 2 }), 0, 'single pictures chosen never grow')
  assert.equal(newSince([], live), 0, 'a collection no longer in the bucket says nothing')
})

test('Publish says what is missing, in the order the page asks', () => {
  const ready = { tokenSaved: true, chosen: 1, shown: 8, unready: 0, leaveOut: false, title: 'Family photos', who: 'link', password: '', passwordSet: false }
  assert.equal(whyNotYet(ready), null)
  assert.equal(whyNotYet({ ...ready, chosen: 0, shown: 0 }), 'Choose at least one collection to show.')
  assert.equal(whyNotYet({ ...ready, shown: 0, unready: 3 }), 'None of the pictures you chose has a preview yet. Back up again to send them.')
  assert.equal(whyNotYet({ ...ready, unready: 3 }), 'Tick “Publish without them for now” above, or back up again first.')
  assert.equal(whyNotYet({ ...ready, unready: 3, leaveOut: true }), null)
  assert.equal(whyNotYet({ ...ready, title: '  ' }), 'Give the gallery a title.')
  assert.equal(whyNotYet({ ...ready, who: 'password' }), 'Type a password for visitors.')
  assert.equal(whyNotYet({ ...ready, who: 'password', passwordSet: true }), null, 'the one set before still holds')
  assert.equal(whyNotYet({ ...ready, who: 'password', password: 'kettle' }), 'The password needs at least 8 characters.')
  assert.equal(whyNotYet({ ...ready, tokenSaved: false }), 'Save your Cloudflare API token first.')
  assert.equal(whyNotYet({ ...ready, tokenSaved: false, chosen: 0, shown: 0 }), 'Choose at least one collection to show.')
})

test('a publish that did not finish says what it left, and that the backup was not touched', () => {
  assert.deepEqual(leftAsItWas(false, 2), ['Nothing was made in your Cloudflare account.', 'Your backup was not touched.'])
  assert.deepEqual(leftAsItWas(false, 5), [
    'Nobody can see a gallery yet. Some of its pages may already be in your Cloudflare account, out of sight; publishing again finishes the job.',
    'Your backup was not touched.',
  ])
  assert.deepEqual(leftAsItWas(true, 2), ['Your gallery is still up, as it was.', 'Your backup was not touched.'])
  assert.deepEqual(leftAsItWas(true, 6), [
    'Your gallery is still up, though it may show some of your changes; publishing again finishes the job.',
    'Your backup was not touched.',
  ])
  for (const said of [...leftAsItWas(false, 5), ...leftAsItWas(true, 6)]) assert.ok(!said.includes('\u2014'))
})
