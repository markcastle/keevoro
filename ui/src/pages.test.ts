import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'
import { PAGE_SIZES, choosePageSize, pageHolding, pageOf, pagesWords, savedPageSize } from './pages.ts'

const KEY = 'keevoro-duplicates-per-page'

// A stand-in for the window's storage, which node does not have.
function storage(start: Record<string, string> = {}) {
  const held = new Map(Object.entries(start))
  return {
    getItem: (k: string) => held.get(k) ?? null,
    setItem: (k: string, v: string) => void held.set(k, v),
    removeItem: (k: string) => void held.delete(k),
  }
}

const g = globalThis as { localStorage?: unknown }
afterEach(() => {
  delete g.localStorage
})

test('the sizes on offer, smallest first', () => {
  assert.deepEqual(PAGE_SIZES, [50, 100, 200, 400])
})

test('a page says which it holds, counting from one', () => {
  assert.deepEqual(pageOf(1_234, 200, 0), { page: 0, pages: 7, first: 1, last: 200 })
  assert.deepEqual(pageOf(1_234, 200, 1), { page: 1, pages: 7, first: 201, last: 400 })
  assert.deepEqual(pageOf(1_234, 200, 6), { page: 6, pages: 7, first: 1_201, last: 1_234 })
})

test('a page past the end is the last, and one before the start is the first', () => {
  assert.deepEqual(pageOf(120, 50, 9), { page: 2, pages: 3, first: 101, last: 120 })
  assert.deepEqual(pageOf(120, 50, -1), { page: 0, pages: 3, first: 1, last: 50 })
})

test('an empty list is one empty page', () => {
  assert.deepEqual(pageOf(0, 50, 0), { page: 0, pages: 1, first: 0, last: 0 })
})

test('a new size keeps the first one shown on the page', () => {
  // 201 to 400 at 200 a page; at 50 a page, 201 is on the fifth page (201 to 250).
  assert.equal(pageHolding(1, 200, 50), 4)
  // 151 to 200 at 50 a page; at 400 a page, 151 is on the first.
  assert.equal(pageHolding(3, 50, 400), 0)
  // 101 to 120 at 50 a page; at 100 a page, 101 starts the second.
  assert.equal(pageHolding(2, 50, 100), 1)
})

test('the line says which are shown, with thousands marked', () => {
  assert.equal(pagesWords(pageOf(1_234, 200, 1), 1_234), 'Showing 201 to 400 of 1,234')
  assert.equal(pagesWords(pageOf(120, 50, 2), 120), 'Showing 101 to 120 of 120')
  assert.equal(pagesWords(pageOf(120, 200, 0), 120), 'Showing all 120')
  assert.equal(pagesWords(pageOf(51, 50, 1), 51), 'Showing 51 of 51')
})

test('the size is remembered on this computer', () => {
  g.localStorage = storage()
  assert.equal(savedPageSize(), 200, 'the usual, until one is chosen')
  choosePageSize(50)
  assert.equal(savedPageSize(), 50)
})

test('anything else in storage is the usual size', () => {
  g.localStorage = storage({ [KEY]: '73' })
  assert.equal(savedPageSize(), 200)
  g.localStorage = storage({ [KEY]: 'lots' })
  assert.equal(savedPageSize(), 200)
})

test('with no storage it is the usual size, and choosing does no harm', () => {
  const broken = () => {
    throw new Error('no storage here')
  }
  g.localStorage = { getItem: broken, setItem: broken }
  assert.equal(savedPageSize(), 200)
  assert.doesNotThrow(() => choosePageSize(400))
  delete g.localStorage
  assert.equal(savedPageSize(), 200)
  assert.doesNotThrow(() => choosePageSize(400))
})
