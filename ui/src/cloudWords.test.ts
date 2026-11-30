import assert from 'node:assert/strict'
import { test } from 'node:test'
import { archivedNote, archivedSaid, inCloud, listedSoFar, listingCostAnyway, picturesNotShown, providerOf } from './cloudWords.ts'

test('a place is in cloud storage by how a cloud source’s root is written, never by its name', () => {
  assert.equal(inCloud('s3://family-photos/Photos'), true)
  assert.equal(inCloud('r2://old-backup'), true)
  assert.equal(inCloud('gcs://family/2019'), true)
  assert.equal(inCloud('endpoint://family'), true)
  assert.equal(inCloud('C:\\Users\\You\\Pictures'), false)
  assert.equal(inCloud('/Users/you/s3://Pictures'), false)
  assert.equal(inCloud('\\\\NAS\\Photos'), false)
})

test('the service is named as a person knows it', () => {
  assert.equal(providerOf('s3://family-photos'), 'Amazon S3')
  assert.equal(providerOf('gcs://family-photos'), 'Google Cloud Storage')
  assert.equal(providerOf('r2://family-photos'), 'Cloudflare R2')
  assert.equal(providerOf('endpoint://family-photos'), 'the storage')
  assert.equal(
    listingCostAnyway('s3://family-photos'),
    'Listing it takes one request to Amazon S3 for each 1,000 files in it, and Amazon S3 may charge for them.',
  )
})

test('why there are no pictures is one sentence, naming who charges only where they do', () => {
  assert.equal(
    picturesNotShown('s3://family-photos/Photos'),
    'Pictures aren’t shown for cloud storage yet, because each one would have to be downloaded, which Amazon S3 charges for.',
  )
  assert.match(picturesNotShown('gcs://family'), /which Google Cloud Storage charges for\.$/)
  assert.match(picturesNotShown('r2://family'), /which most cloud storage charges for\.$/)
  for (const place of ['s3://a', 'r2://a', 'gcs://a', 'endpoint://a']) {
    const said = picturesNotShown(place)
    assert.equal(said.split('. ').length, 1, 'one sentence')
    assert.ok(!said.includes('—'), 'no em dash')
  }
})

test('progress and archive storage are said plainly', () => {
  assert.equal(listedSoFar(1), '1 file listed so far')
  assert.equal(listedSoFar(48_210), '48,210 files listed so far')
  assert.equal(archivedNote('1.2 GB'), '1.2 GB in archive storage, which can’t be read until restored')
  assert.equal(
    archivedSaid(1, 'Amazon S3'),
    '1 file here is in archive storage, which can’t be read until restored, so Keevoro can’t back it up. To include it, restore it in Amazon S3 first.',
  )
  assert.match(archivedSaid(96, 'Amazon S3'), /^96 files here are in archive storage/)
})
