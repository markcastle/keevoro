// A long list shown a page at a time: which page holds what, the line that
// says so, and how many a person chose to see on a page. That choice is
// remembered on this computer like the theme: it is only how the window
// draws, so it is not kept in the register.

export const PAGE_SIZES = [50, 100, 200, 400] as const
export type PageSize = (typeof PAGE_SIZES)[number]

/** What is shown with nothing chosen: enough to look through, not a wall of rows. */
export const USUAL_PAGE_SIZE: PageSize = 200

const KEY = 'keevoro-duplicates-per-page'

/** One page of a list: which it is, of how many, and the first and last shown, counting from one. */
export type Page = { page: number; pages: number; first: number; last: number }

/** The page asked for, kept within the list, of `total` at `size` a page. */
export function pageOf(total: number, size: number, page: number): Page {
  const pages = Math.max(1, Math.ceil(total / size))
  const at = Math.min(Math.max(page, 0), pages - 1)
  return { page: at, pages, first: total === 0 ? 0 : at * size + 1, last: Math.min(total, (at + 1) * size) }
}

/** The page at `to` a page that holds the first one shown on `page` at `from` a page. */
export const pageHolding = (page: number, from: number, to: number) => Math.floor((page * from) / to)

const said = (n: number) => n.toLocaleString('en-GB')

/** "Showing 201 to 400 of 1,234", or "Showing all 120" when one page holds them all. */
export function pagesWords(shown: Page, total: number): string {
  if (shown.pages === 1) return `Showing all ${said(total)}`
  if (shown.first === shown.last) return `Showing ${said(shown.first)} of ${said(total)}`
  return `Showing ${said(shown.first)} to ${said(shown.last)} of ${said(total)}`
}

export function savedPageSize(): PageSize {
  try {
    const saved = Number(localStorage.getItem(KEY))
    return PAGE_SIZES.find((size) => size === saved) ?? USUAL_PAGE_SIZE
  } catch {
    // No storage (a private window, say): the usual.
    return USUAL_PAGE_SIZE
  }
}

export function choosePageSize(size: PageSize) {
  try {
    localStorage.setItem(KEY, String(size))
  } catch {
    // It still applies for now; it just will not be remembered.
  }
}
