import assert from 'node:assert/strict'
import { test } from 'node:test'
import { storageCostDetail, storageCostWords } from './storageCostWords.ts'

const GB = 1024 * 1024 * 1024

test('Cloudflare R2: free to a point, then a charge, said with the size of this backup', () => {
  assert.equal(storageCostWords('r2', 0, ''), 'Cloudflare may charge you for what you store here. The first 10 GB is free.')
  assert.match(storageCostWords('r2', 2 * GB, '2.0 GB'), /This backup is about 2\.0 GB, which fits in that today\.$/)
  assert.match(storageCostWords('r2', 240 * GB, '240.0 GB'), /This backup is about 240\.0 GB, so expect a monthly charge\.$/)
})

test('the others say who charges, and never a price', () => {
  assert.equal(storageCostWords('s3', 0, ''), 'Amazon charges you for what you store here, by how much is kept each month.')
  assert.match(storageCostWords('gcs', 5 * GB, '5.0 GB'), /^Google charges you .* This backup is about 5\.0 GB\.$/)
  assert.match(storageCostWords('endpoint', 0, ''), /^This service may charge you/)
  for (const kind of ['r2', 's3', 'gcs', 'endpoint'] as const) {
    assert.doesNotMatch(storageCostWords(kind, 240 * GB, '240.0 GB') + storageCostDetail(kind), /[$£€]/)
    assert.match(storageCostDetail(kind), /bills you directly; Keevoro never charges for storage/)
  }
})
