// What is said, before connecting cloud storage to back up to, about who
// charges for it. Cloud storage is rented: the provider bills the person
// directly, by how much is stored each month. Keevoro says so plainly and
// leaves the choice to the person. No prices are given here, because they
// change; "Compare providers" fetches today's.

export type CloudKind = 'r2' | 's3' | 'gcs' | 'endpoint'

/** What Cloudflare stores without charge, at the time of writing. */
export const R2_FREE_BYTES = 10 * 1024 * 1024 * 1024

const WHO: Record<CloudKind, string> = {
  r2: 'Cloudflare',
  s3: 'Amazon',
  gcs: 'Google',
  endpoint: 'This service',
}

/**
 * The sentence or two shown under the form. `keptBytes` is 0 when nothing
 * is chosen yet; `sized` is that size in words, such as "240.0 GB".
 */
export function storageCostWords(kind: CloudKind, keptBytes: number, sized: string): string {
  const about = keptBytes > 0 ? `about ${sized}` : null
  if (kind === 'r2') {
    const first = 'Cloudflare may charge you for what you store here. The first 10 GB is free.'
    if (!about) return first
    return keptBytes <= R2_FREE_BYTES
      ? `${first} This backup is ${about}, which fits in that today.`
      : `${first} This backup is ${about}, so expect a monthly charge.`
  }
  const may = kind === 'endpoint' ? 'This service may charge' : `${WHO[kind]} charges`
  return `${may} you for what you store here, by how much is kept each month.${about ? ` This backup is ${about}.` : ''}`
}

/** The detail behind the "i". */
export function storageCostDetail(kind: CloudKind): string {
  const who = kind === 'endpoint' ? 'The service' : WHO[kind]
  const free = kind === 'r2' ? ' Cloudflare does not charge for downloading your files again.' : ''
  return `${who} bills you directly; Keevoro never charges for storage and takes no share.${free} Prices change, so check theirs before you rely on a figure. “Compare providers” shows today’s prices side by side.`
}
