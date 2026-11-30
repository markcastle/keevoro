import assert from 'node:assert/strict'
import { test } from 'node:test'
import { demoComparison } from './demoPrices.ts'

const now = new Date(2026, 10, 2, 12, 0)
const kinds = (gigabytes: number, kind: Parameters<typeof demoComparison>[3], bigFourOnly: boolean) =>
  demoComparison(gigabytes, 'GBP', now, kind, bigFourOnly).options

test('the demo shows everything, subscriptions or object storage, as asked', () => {
  const all = kinds(2000, 'everything', false)
  assert.ok(all.some((o) => o.kind === 'object') && all.some((o) => o.kind === 'consumer'))
  assert.ok(kinds(2000, 'objectStorage', false).every((o) => o.kind === 'object'))
  const plans = kinds(2000, 'subscriptions', false)
  assert.ok(plans.length > 0 && plans.every((o) => o.kind === 'consumer'))
})

test('the demo’s big four are Apple, Google, Amazon and Microsoft', () => {
  const providers = new Set(kinds(1000, 'everything', true).map((o) => o.provider))
  assert.deepEqual([...providers].sort(), ['apple', 'aws-s3', 'azure', 'gcs', 'google', 'microsoft'])
  assert.ok(kinds(1000, 'everything', false).some((o) => o.provider === 'backblaze-b2'))
})

test('the demo has a choice that leaves nothing: no subscription holds 10 TB', () => {
  assert.deepEqual(kinds(10000, 'subscriptions', false), [])
  assert.ok(kinds(10000, 'objectStorage', true).length > 0)
})
