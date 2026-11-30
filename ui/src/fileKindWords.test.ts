import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ending, kindWords } from './fileKindWords.ts'

test('a file with no picture says what kind it is', () => {
  assert.equal(kindWords('Poster final.psd', false), 'PSD file')
  assert.equal(kindWords('Holiday.MOV', true), 'MOV video')
  assert.equal(kindWords('archive.tar.gz', false), 'GZ file')
})

test('with no ending to go by, nothing is made up', () => {
  assert.equal(kindWords('README', false), null)
  assert.equal(kindWords('clip', true), 'Video')
  assert.equal(ending('.hidden'), null)
  assert.equal(ending('ends with a dot.'), null)
  assert.equal(ending('odd.name with spaces'), null)
})
