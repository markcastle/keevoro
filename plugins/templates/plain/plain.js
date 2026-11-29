// Plain: Keevoro's first gallery look.
//
// Reads gallery.json, then the gallery's list a part at a time, and lays
// the pictures out in a grid, one collection after another. Choosing a
// picture opens it in a viewer that fills the window. Everything comes
// from the gallery's own address; nothing is remembered about the
// visitor once the page is closed. The contract this follows is
// docs/gallery-templates.md in Keevoro's repository.

'use strict'

;(function plain() {
  const CONTRACT = 'template@1'
  // A collection this long is split by month, when its dates allow.
  const MONTHS_FROM = 60
  // How close to the end of the page the next part is fetched, in pixels.
  const AHEAD = 1600

  const $ = (id) => document.getElementById(id)
  const root = document.documentElement
  const main = $('pictures')
  const viewer = $('viewer')
  // Dates are the camera's own wall-clock time, with no time zone, so they
  // are read and written as UTC to stay exactly as recorded.
  const shown = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })
  const monthShown = new Intl.DateTimeFormat('en-GB', { month: 'long', year: 'numeric', timeZone: 'UTC' })

  let gallery = null
  let collections = new Map()
  let items = []
  let nextPart = 0
  let fetching = null
  let watcher = null
  let current = -1
  // Where the next picture goes: its collection, the grid in it, and the
  // month that grid is for.
  let section = null
  let grid = null
  let month = null

  // ---- Reading the gallery ----

  function fill(path, values) {
    return path.replace(/\{(part|id|name)\}/g, (_, key) => encodeURIComponent(String(values[key] ?? '')))
  }

  async function fetchJson(path) {
    const answer = await fetch(path, { credentials: 'same-origin', cache: 'no-cache' })
    if (!answer.ok) throw new Error(`${path} answered ${answer.status}`)
    return answer.json()
  }

  async function start() {
    // From the beginning, as when Try again is pressed.
    for (const old of main.querySelectorAll('.collection')) old.remove()
    items = []
    section = null
    grid = null
    month = null
    nextPart = 0
    main.setAttribute('aria-busy', 'true')
    showOnly('loading')
    try {
      gallery = await fetchJson('gallery.json')
      if (gallery.contract !== CONTRACT) throw new Error(`This look reads ${CONTRACT}, not ${gallery.contract}`)
      applySettings(gallery.settings || {})
      const title = String(gallery.title || 'Gallery')
      $('title').textContent = title
      document.title = title
      const first = await fetchJson(fill(gallery.paths.list, { part: 0 }))
      collections = new Map((first.collections || []).map((c) => [c.id, c]))
      $('summary').textContent = summary([...collections.values()])
      nextPart = 1
      if (!first.items || first.items.length === 0) {
        showOnly('empty')
        return
      }
      showOnly('pictures')
      add(first.items)
      watchTheEnd()
    } catch (problem) {
      // Said on the page for the visitor; nothing is sent anywhere.
      showOnly('problem')
      $('again').focus()
      console.warn(problem)
    } finally {
      main.removeAttribute('aria-busy')
    }
  }

  function showOnly(which) {
    $('loading').hidden = which !== 'loading'
    main.hidden = which !== 'pictures' && which !== 'loading'
    $('problem').hidden = which !== 'problem'
    $('empty').hidden = which !== 'empty'
  }

  function applySettings(settings) {
    const word = (value) => String(value ?? '').trim().toLowerCase()
    const accents = ['blue', 'green', 'orange', 'pink', 'purple', 'graphite']
    const accent = word(settings.accent)
    root.dataset.accent = accents.includes(accent) ? accent : 'blue'
    const columns = word(settings.columns)
    root.dataset.columns = ['fewer', 'more'].includes(columns) ? columns : 'standard'
    root.dataset.names = settings.names === true ? 'true' : 'false'
  }

  function count(n, one, many) {
    return `${n.toLocaleString('en-GB')} ${n === 1 ? one : many}`
  }

  function summary(all) {
    if (all.length === 0) return ''
    const photos = all.reduce((sum, c) => sum + (c.photos || 0), 0)
    const videos = all.reduce((sum, c) => sum + (c.videos || 0), 0)
    const what = [photos && count(photos, 'photo', 'photos'), videos && count(videos, 'video', 'videos')].filter(Boolean)
    return `${what.join(' and ')}, in ${count(all.length, 'collection', 'collections')}`
  }

  // ---- More of the list as the visitor scrolls ----

  function watchTheEnd() {
    if (nextPart >= gallery.parts) return
    if (!watcher) {
      watcher = new IntersectionObserver((seen) => seen.some((s) => s.isIntersecting) && more(), {
        rootMargin: `0px 0px ${AHEAD}px 0px`,
      })
    }
    watcher.observe($('end'))
  }

  function more() {
    if (fetching || nextPart >= gallery.parts) return fetching
    $('more').hidden = true
    fetching = fetchJson(fill(gallery.paths.list, { part: nextPart }))
      .then((part) => {
        nextPart += 1
        add(part.items || [])
      })
      .catch((problem) => {
        $('more').hidden = false
        console.warn(problem)
      })
      .finally(() => {
        fetching = null
        if (nextPart >= gallery.parts && watcher) watcher.disconnect()
        else if (watcher && $('end').getBoundingClientRect().top < innerHeight + AHEAD) setTimeout(more, 0)
      })
    return fetching
  }

  // ---- Drawing the grid ----

  function add(newItems) {
    const made = document.createDocumentFragment()
    for (const item of newItems) {
      const index = items.length
      items.push(item)
      if (!section || section.dataset.collection !== item.collection) {
        startCollection(item.collection, made)
      }
      const itemMonth = monthOf(item)
      if (section.dataset.months === 'yes' && itemMonth && itemMonth !== month) {
        month = itemMonth
        const heading = document.createElement('h3')
        heading.className = 'month'
        heading.textContent = monthWords(itemMonth)
        grid = document.createElement('ul')
        grid.className = 'grid'
        grid.setAttribute('role', 'list')
        section.append(heading, grid)
      }
      grid.append(tile(item, index))
    }
    main.append(made)
  }

  function startCollection(id, into) {
    const about = collections.get(id) || { id, title: '', within: [], photos: 0, videos: 0 }
    section = document.createElement('section')
    section.className = 'collection'
    section.dataset.collection = id
    section.dataset.months = (about.photos || 0) + (about.videos || 0) >= MONTHS_FROM && spansMonths(about) ? 'yes' : 'no'
    const head = document.createElement('header')
    head.className = 'collection-head'
    if (about.within && about.within.length) {
      const within = document.createElement('p')
      within.className = 'within'
      within.textContent = about.within.join(' / ')
      head.append(within)
    }
    const title = document.createElement('h2')
    title.className = 'collection-title'
    title.textContent = about.title || 'Untitled'
    const line = document.createElement('p')
    line.className = 'collection-about'
    line.textContent = collectionAbout(about)
    head.append(title, line)
    grid = document.createElement('ul')
    grid.className = 'grid'
    grid.setAttribute('role', 'list')
    section.append(head, grid)
    month = null
    // A collection in the same batch goes into the batch; otherwise it
    // follows what is already on the page.
    into.append(section)
  }

  function spansMonths(about) {
    return Boolean(about.from && about.to && about.from.slice(0, 7) !== about.to.slice(0, 7))
  }

  function collectionAbout(about) {
    const parts = []
    const range = dateRange(about.from, about.to)
    if (range) parts.push(range)
    const what = [
      about.photos && count(about.photos, 'photo', 'photos'),
      about.videos && count(about.videos, 'video', 'videos'),
    ].filter(Boolean)
    if (what.length) parts.push(what.join(' and '))
    return parts.join(', ')
  }

  function day(text) {
    const [y, m, d] = text.split('-').map(Number)
    return new Date(Date.UTC(y, m - 1, d))
  }

  function dateRange(from, to) {
    if (!from) return ''
    if (!to || from === to) return shown.format(day(from))
    const a = day(from)
    const b = day(to)
    const sameYear = a.getUTCFullYear() === b.getUTCFullYear()
    const sameMonth = sameYear && a.getUTCMonth() === b.getUTCMonth()
    if (sameMonth) return `${a.getUTCDate()} to ${shown.format(b)}`
    if (sameYear) {
      const start = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long', timeZone: 'UTC' }).format(a)
      return `${start} to ${shown.format(b)}`
    }
    return `${shown.format(a)} to ${shown.format(b)}`
  }

  function monthOf(item) {
    return item.taken && item.taken.length >= 7 ? item.taken.slice(0, 7) : null
  }

  function monthWords(yearMonth) {
    const [y, m] = yearMonth.split('-').map(Number)
    return monthShown.format(new Date(Date.UTC(y, m - 1, 1)))
  }

  function takenWords(item) {
    const t = item.taken
    if (!t) return ''
    if (t.length >= 10) return shown.format(day(t.slice(0, 10)))
    if (t.length >= 7) return monthWords(t.slice(0, 7))
    return t.slice(0, 4)
  }

  function duration(seconds) {
    if (!(seconds > 0)) return ''
    const whole = Math.round(seconds)
    const m = Math.floor(whole / 60)
    const s = String(whole % 60).padStart(2, '0')
    return `${m}:${s}`
  }

  function picture(item, size) {
    const has = (name) => Array.isArray(item.previews) && item.previews.includes(name)
    if (item.kind === 'video') return has('poster') ? fill(gallery.paths.poster, item) : ''
    if (size === 'display' && has('display')) return fill(gallery.paths.display, item)
    return has('thumb') ? fill(gallery.paths.thumb, item) : ''
  }

  function describe(item) {
    const words = [item.kind === 'video' ? 'Video' : 'Photo', item.name]
    const when = takenWords(item)
    if (when) words.push(when)
    if (item.kind === 'video' && duration(item.duration)) words.push(duration(item.duration))
    return words.join(', ')
  }

  const pattern = $('tile')

  function tile(item, index) {
    const cell = pattern.content.firstElementChild.cloneNode(true)
    const button = cell.querySelector('.tile')
    const img = cell.querySelector('.thumb')
    button.dataset.index = String(index)
    button.setAttribute('aria-label', describe(item))
    img.alt = item.name || ''
    img.addEventListener('load', () => img.classList.add('ready'), { once: true })
    img.addEventListener('error', () => img.classList.add('ready'), { once: true })
    img.src = picture(item, 'thumb')
    if (item.kind === 'video') {
      const badge = cell.querySelector('.badge')
      badge.hidden = false
      badge.querySelector('.badge-time').textContent = duration(item.duration)
    }
    cell.querySelector('.cell-name').textContent = item.name || ''
    button.addEventListener('click', () => open(index))
    return cell
  }

  // ---- The viewer ----

  const image = $('viewer-image')
  const video = $('viewer-video')

  function open(index) {
    show(index)
    if (!viewer.open) viewer.showModal()
    $('viewer-close').focus()
  }

  function show(index) {
    if (index < 0 || index >= items.length) return
    current = index
    const item = items[index]
    const playable = item.kind === 'video' && Array.isArray(item.previews) && item.previews.includes('video')
    $('viewer-name').textContent = item.name || ''
    $('viewer-date').textContent = takenWords(item)
    const about = collections.get(item.collection)
    const position = positionInCollection(index)
    $('viewer-count').textContent =
      about && position ? `${position.at.toLocaleString('en-GB')} of ${position.of.toLocaleString('en-GB')} in ${about.title}` : ''
    video.pause()
    if (playable) {
      image.hidden = true
      image.removeAttribute('src')
      video.hidden = false
      video.poster = picture(item, 'display')
      video.src = fill(gallery.paths.video, item)
      video.setAttribute('aria-label', describe(item))
    } else {
      video.hidden = true
      video.removeAttribute('src')
      video.load()
      image.hidden = false
      image.alt = item.name || ''
      if (item.w && item.h) {
        image.width = item.w
        image.height = item.h
      } else {
        image.removeAttribute('width')
        image.removeAttribute('height')
      }
      // The small picture is already here; the large one replaces it once
      // it has arrived, so the viewer never shows an empty space.
      const small = picture(item, 'thumb')
      const large = picture(item, 'display')
      image.src = small || large
      if (large && large !== small) {
        image.classList.add('fading')
        const loader = new Image()
        loader.decoding = 'async'
        loader.onload = () => {
          if (current === index) {
            image.src = large
            image.classList.remove('fading')
          }
        }
        loader.onerror = () => image.classList.remove('fading')
        loader.src = large
      } else {
        image.classList.remove('fading')
      }
    }
    $('viewer-note').hidden = !(item.kind === 'video' && !playable)
    const download = $('viewer-download')
    if (gallery.downloadOriginals === true && gallery.paths.original) {
      download.hidden = false
      download.href = fill(gallery.paths.original, item)
      download.download = item.name || ''
      download.setAttribute('aria-label', `Download the original of ${item.name}`)
    } else {
      download.hidden = true
      download.removeAttribute('href')
    }
    $('viewer-previous').disabled = index === 0
    $('viewer-next').disabled = index === items.length - 1 && nextPart >= gallery.parts
    preload(index + 1)
  }

  function positionInCollection(index) {
    const item = items[index]
    const about = collections.get(item.collection)
    if (!about) return null
    let at = 0
    for (let i = index; i >= 0 && items[i].collection === item.collection; i -= 1) at += 1
    return { at, of: (about.photos || 0) + (about.videos || 0) }
  }

  function preload(index) {
    const item = items[index]
    if (!item || item.kind === 'video') return
    const large = picture(item, 'display')
    if (large) {
      const next = new Image()
      next.decoding = 'async'
      next.src = large
    }
  }

  async function step(by) {
    const to = current + by
    if (to >= items.length && nextPart < gallery.parts) await more()
    if (to >= 0 && to < items.length) show(to)
  }

  // Back to the picture the visitor was looking at, which is where they
  // are in the grid: the one that opened the viewer, unless they moved on
  // from it.
  function focusBack() {
    const back = main.querySelector(`.tile[data-index="${current}"]`)
    if (back && document.activeElement !== back) {
      back.focus({ preventScroll: true })
      back.scrollIntoView({ block: 'nearest' })
    }
  }

  function close() {
    video.pause()
    if (viewer.open) viewer.close()
    focusBack()
  }

  // Escape closes the viewer here, so focus goes straight back to the
  // picture rather than first to wherever the browser would put it.
  viewer.addEventListener('cancel', (event) => {
    event.preventDefault()
    close()
  })
  viewer.addEventListener('close', () => {
    video.pause()
    focusBack()
  })

  viewer.addEventListener('keydown', (event) => {
    if (event.target === video && (event.key === 'ArrowLeft' || event.key === 'ArrowRight')) return
    if (event.key === 'ArrowRight') {
      event.preventDefault()
      step(1)
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault()
      step(-1)
    }
  })

  // A click on the space around the picture closes the viewer, as it does
  // in most photo apps.
  $('viewer-stage').addEventListener('click', (event) => {
    if (event.target === event.currentTarget) close()
  })
  $('viewer-close').addEventListener('click', close)
  $('viewer-previous').addEventListener('click', () => step(-1))
  $('viewer-next').addEventListener('click', () => step(1))

  // Swiping left or right, with a finger or a pen.
  let pressed = null
  const stage = $('viewer-stage')
  stage.addEventListener('pointerdown', (event) => {
    if (event.pointerType === 'mouse') return
    pressed = { x: event.clientX, y: event.clientY }
  })
  stage.addEventListener('pointerup', (event) => {
    if (!pressed) return
    const dx = event.clientX - pressed.x
    const dy = event.clientY - pressed.y
    pressed = null
    if (Math.abs(dx) > 48 && Math.abs(dx) > Math.abs(dy) * 1.5) step(dx < 0 ? 1 : -1)
  })
  stage.addEventListener('pointercancel', () => {
    pressed = null
  })

  $('again').addEventListener('click', start)
  $('more-again').addEventListener('click', more)

  start()
})()
