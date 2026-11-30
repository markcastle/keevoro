import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chooseBigFourOnly, chooseCompareKind, chooseUsableOnly, savedBigFourOnly, savedCompareKind, savedUsableOnly } from './compareView.ts'

/** This computer's storage, as the window has it, in memory. */
function storage(): Map<string, string> {
  const kept = new Map<string, string>()
  ;(globalThis as { localStorage?: unknown }).localStorage = {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  }
  return kept
}

test('the comparison opens on object storage, from everyone, until another is chosen', () => {
  storage()
  assert.equal(savedCompareKind(), 'objectStorage')
  assert.equal(savedBigFourOnly(), false)
  assert.equal(savedUsableOnly(), false, 'every row, until only what Keevoro can use is asked for')
})

test('the kind and the big four are remembered on this computer', () => {
  const kept = storage()
  chooseCompareKind('subscriptions')
  chooseBigFourOnly(true)
  assert.equal(savedCompareKind(), 'subscriptions')
  assert.equal(savedBigFourOnly(), true)
  chooseCompareKind('everything')
  chooseBigFourOnly(false)
  assert.equal(savedCompareKind(), 'everything')
  assert.equal(savedBigFourOnly(), false)
  chooseUsableOnly(true)
  assert.equal(savedUsableOnly(), true)
  chooseUsableOnly(false)
  assert.equal(savedUsableOnly(), false)
  assert.deepEqual([...kept.keys()].sort(), ['keevoro-compare-big-four', 'keevoro-compare-kind', 'keevoro-compare-usable-only'])
})

test('anything odd kept, or no storage at all, gives the usual', () => {
  const kept = storage()
  kept.set('keevoro-compare-kind', 'cheap')
  kept.set('keevoro-compare-big-four', 'maybe')
  kept.set('keevoro-compare-usable-only', 'yes')
  assert.equal(savedCompareKind(), 'objectStorage')
  assert.equal(savedBigFourOnly(), false)
  assert.equal(savedUsableOnly(), false)
  ;(globalThis as { localStorage?: unknown }).localStorage = {
    getItem: () => {
      throw new Error('no storage here')
    },
    setItem: () => {
      throw new Error('no storage here')
    },
  }
  assert.equal(savedCompareKind(), 'objectStorage')
  assert.equal(savedUsableOnly(), false)
  assert.doesNotThrow(() => chooseCompareKind('everything'))
  assert.doesNotThrow(() => chooseUsableOnly(true))
})
