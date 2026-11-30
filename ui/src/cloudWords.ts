// Words for a cloud source (a bucket, or a folder in one, added as a
// source) on the screens that look into a place: where the space goes and
// the look inside. Both are made from a list of what is in it, which costs
// requests, so what is said before listing, while listing and after is
// here, kept pure so it is tested without a window.

/** Is this place in cloud storage, as a cloud source's root is written? */
export const inCloud = (place: string) => /^(r2|s3|gcs|endpoint):\/\//.test(place)

/** The service a place in cloud storage is kept by, as a person knows it. */
export function providerOf(place: string) {
  if (place.startsWith('s3://')) return 'Amazon S3'
  if (place.startsWith('gcs://')) return 'Google Cloud Storage'
  if (place.startsWith('r2://')) return 'Cloudflare R2'
  return 'the storage'
}

/** Said when Keevoro could not say how many files: what a listing costs, in general. */
export function listingCostAnyway(place: string) {
  const provider = providerOf(place)
  return `Listing it takes one request to ${provider} for each 1,000 files in it, and ${provider} may charge for them.`
}

/**
 * Why a look inside cloud storage is a list: one sentence. Amazon and
 * Google charge for downloading, which a picture of each file would need;
 * other storage is spoken of in general, since some charges nothing.
 */
export function picturesNotShown(place: string) {
  const provider = providerOf(place)
  const charges = provider === 'Amazon S3' || provider === 'Google Cloud Storage' ? provider : 'most cloud storage'
  return `Pictures aren’t shown for cloud storage yet, because each one would have to be downloaded, which ${charges} charges for.`
}

/** How far a listing has got: "12,000 files listed so far". */
export function listedSoFar(files: number) {
  return `${files.toLocaleString('en-GB')} ${files === 1 ? 'file' : 'files'} listed so far`
}

/** What is said of files in archive storage on the map, beside a box. */
export function archivedNote(bytes: string) {
  return `${bytes} in archive storage, which can’t be read until restored`
}

/** What is said above a look inside of files in archive storage. */
export function archivedSaid(files: number, provider: string) {
  const [are, them] = files === 1 ? ['is', 'it'] : ['are', 'them']
  return `${files.toLocaleString('en-GB')} ${files === 1 ? 'file' : 'files'} here ${are} in archive storage, which can’t be read until restored, so Keevoro can’t back ${them} up. To include ${them}, restore ${them} in ${provider} first.`
}
