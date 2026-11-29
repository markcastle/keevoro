// What a person last chose to see in the comparison of cloud storage: which
// kinds of storage, and whether only the big four. Remembered on this
// computer like how the space is shown (./spaceView.ts): it only narrows
// what the sheet shows, so it is not kept in the register.
//
// Unset or unreadable, it is object storage from everyone, decided by the
// owner: the sheet opens on places Keevoro can back up to.

import type { StorageKind } from './stratus'

const KIND = 'keevoro-compare-kind'
const BIG_FOUR = 'keevoro-compare-big-four'
const KINDS: StorageKind[] = ['everything', 'subscriptions', 'objectStorage']

function read(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    // No storage (a private window, say): the usual.
    return null
  }
}

function choose(key: string, value: string) {
  try {
    localStorage.setItem(key, value)
  } catch {
    // It still applies for now; it just will not be remembered.
  }
}

export function savedCompareKind(): StorageKind {
  const kept = read(KIND)
  return KINDS.find((k) => k === kept) ?? 'objectStorage'
}
export const chooseCompareKind = (kind: StorageKind) => choose(KIND, kind)
export const savedBigFourOnly = () => read(BIG_FOUR) === 'on'
export const chooseBigFourOnly = (on: boolean) => choose(BIG_FOUR, on ? 'on' : 'off')
