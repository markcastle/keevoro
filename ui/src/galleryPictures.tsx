// Choosing single pictures in one collection for a gallery, opened from
// its row on Share a gallery with "Choose pictures".
//
// It is a page of its own with ‹ Back, as looking inside a collection is
// everywhere else in Keevoro (the Photos screen, Look inside), not a panel
// opened under the row: a collection can hold hundreds of pictures, and a
// grid of them squeezed into one row of a form would be a box inside a
// box. It reuses what those screens are made of: the same virtual grid
// (only what is near the screen is drawn), the same tiles, tick and closer
// look, and the same picture loader, asked by the gallery's own ids, which
// are the ids Keevoro's previews take. A tile that leaves the screen drops
// its picture if it has not arrived yet.
//
// Nothing is published from here. Done (or Back) goes back to the page
// with the ticks in the choices, and Publish sends them.

import { useEffect, useRef, useState } from 'react'
import type { Backend, GalleryCollection, GalleryPicture } from './backend'
import { thousands } from './format'
import { BY_HAND_SAID, cannotChooseWords, chosenOfWords } from './galleryChoice'
import { photoKey } from './pictureQueue'
import { Picture, Viewer } from './pictures'
import { VirtualTiles } from './tiles'

/** How long a click waits to see whether it is the first half of a double click, as on the Photos screen. */
const DOUBLE_CLICK_WAIT = 260

const NOT_READY = 'No preview yet'

export function ChoosePictures(props: {
  api: Backend
  collection: GalleryCollection
  /** The pictures ticked as it opens. */
  ticked: string[]
  /** Back to the page, with the ticks as they are now. */
  onDone: (ticked: string[]) => void
  onProblem: (error: unknown) => void
}) {
  const { api, collection, onProblem } = props
  const [pictures, setPictures] = useState<GalleryPicture[] | null>(null)
  const [ticked, setTicked] = useState(() => new Set(props.ticked))
  const [asList, setAsList] = useState(false)
  const [looking, setLooking] = useState<string | null>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const opening = useRef<number | undefined>(undefined)

  useEffect(() => {
    let current = true
    api
      .galleryPictures(collection.id)
      .then((listed) => current && setPictures(listed.pictures))
      .catch(onProblem)
    return () => {
      current = false
    }
  }, [api, collection.id, onProblem])

  // The page opens at its heading, as any page does.
  useEffect(() => {
    heading.current?.focus()
    heading.current?.scrollIntoView({ block: 'start' })
  }, [])
  useEffect(() => () => window.clearTimeout(opening.current), [])

  const ready = pictures?.filter((p) => p.ready) ?? []
  const notReady = (pictures?.length ?? 0) - ready.length
  const chosen = ready.filter((p) => ticked.has(p.id)).length
  const done = () => props.onDone(ready.filter((p) => ticked.has(p.id)).map((p) => p.id))
  const toggle = (picture: GalleryPicture) => {
    if (!picture.ready) return
    setTicked((now) => {
      const next = new Set(now)
      if (next.has(picture.id)) next.delete(picture.id)
      else next.add(picture.id)
      return next
    })
  }
  const chooseAll = (on: boolean) => setTicked(new Set(on ? ready.map((p) => p.id) : []))
  // A click opens a picture larger; a double click ticks or unticks it, as on the Photos screen.
  const clicked = (id: string) => {
    window.clearTimeout(opening.current)
    opening.current = window.setTimeout(() => setLooking(id), DOUBLE_CLICK_WAIT)
  }
  const doubleClicked = (picture: GalleryPicture) => {
    window.clearTimeout(opening.current)
    toggle(picture)
  }
  const at = pictures && looking ? pictures.findIndex((p) => p.id === looking) : -1
  const name = collection.within && collection.within.length > 0 ? `${collection.title}, in ${collection.within.join(', ')}` : collection.title

  return (
    <section className="gallery-pictures" aria-labelledby="gallery-pictures-heading">
      <header>
        <button className="link back" onClick={done}>
          ‹ Back
        </button>
        <h1 id="gallery-pictures-heading" tabIndex={-1} ref={heading}>
          Choose pictures from {collection.title}
        </h1>
        <p className="status">
          {collection.within && collection.within.length > 0 && <>In {collection.within.join(', ')}. </>}
          Ticked pictures go in your gallery. Click a picture to see it larger. Double-click it, or click its tick, to
          leave it out or put it back.
        </p>
        <div className="gallery-pictures-bar">
          {pictures && ready.length > 1 && (
            <span className="choices">
              <button className="button small" onClick={() => chooseAll(true)} disabled={chosen === ready.length}>
                Choose all
              </button>
              <button className="button small" onClick={() => chooseAll(false)} disabled={chosen === 0}>
                Choose none
              </button>
            </span>
          )}
          {pictures && pictures.length > 0 && (
            <span className="sort">
              <span className="quiet small" id="gallery-pictures-view">
                View
              </span>
              <span className="segmented" role="radiogroup" aria-labelledby="gallery-pictures-view">
                <button role="radio" aria-checked={!asList} onClick={() => setAsList(false)}>
                  Pictures
                </button>
                <button role="radio" aria-checked={asList} onClick={() => setAsList(true)}>
                  List
                </button>
              </span>
            </span>
          )}
        </div>
        {pictures && chosen === 0 && ready.length > 0 && (
          <p className="quiet small">With none chosen, {collection.title} isn’t in your gallery.</p>
        )}
        {pictures && chosen > 0 && chosen < ready.length && <p className="quiet small">{BY_HAND_SAID}</p>}
        {notReady > 0 && <p className="gallery-not-ready small">{cannotChooseWords(notReady)}</p>}
      </header>
      {pictures && pictures.length === 0 && <div className="empty quiet">Nothing here can be shown yet.</div>}
      {pictures && pictures.length > 0 && (
        <VirtualTiles
          key={asList ? 'list' : 'tiles'}
          label={`Pictures in ${name}`}
          list={asList}
          sections={[
            {
              key: collection.id,
              count: pictures.length,
              load: async (from, count) => ({ total: pictures.length, items: pictures.slice(from, from + count) }),
            },
          ]}
          // The list in hand is the truth: a tick changes it, not the page fetched.
          tile={(_, index) => {
            const picture = pictures[index]
            if (!picture) return null
            const on = picture.ready && ticked.has(picture.id)
            const kind = picture.video ? 'Video' : 'Photo'
            if (asList) {
              return (
                <label className={on ? 'file-row gallery-pick-row' : 'file-row gallery-pick-row out'}>
                  <input
                    type="checkbox"
                    checked={on}
                    disabled={!picture.ready}
                    onChange={() => toggle(picture)}
                    aria-describedby={picture.ready ? undefined : 'gallery-pictures-not-ready'}
                  />
                  <span className="file-row-name">{picture.name}</span>
                  {!picture.ready && <span className="badge">{NOT_READY}</span>}
                  <span className="file-row-kind quiet small">{kind}</span>
                </label>
              )
            }
            return (
              <div className={on ? 'tile' : picture.ready ? 'tile out' : 'tile out not-ready'}>
                <button
                  className="look"
                  onClick={() => clicked(picture.id)}
                  onDoubleClick={() => doubleClicked(picture)}
                  aria-label={`Look at ${picture.name}${picture.video ? ', a video' : ''}`}
                >
                  <Picture
                    id={picture.id}
                    name={picture.name}
                    isVideo={picture.video}
                    load={() => api.preview(picture.id)}
                    drop={() => api.notNeeded(photoKey(picture.id))}
                  />
                </button>
                {picture.ready ? (
                  <button
                    className="tick"
                    role="switch"
                    aria-checked={on}
                    aria-label={`Show ${picture.name} in the gallery`}
                    title={on ? 'In your gallery. Click to leave it out.' : 'Left out. Click to put it in your gallery.'}
                    onClick={() => toggle(picture)}
                  >
                    {on ? '✓' : ''}
                  </button>
                ) : (
                  <span className="why" title="Back up again to send its preview, then it can be chosen.">
                    {NOT_READY}
                  </span>
                )}
              </div>
            )
          }}
        />
      )}
      {notReady > 0 && (
        <p className="visually-hidden" id="gallery-pictures-not-ready">
          No preview in your bucket yet, so it can’t be chosen.
        </p>
      )}
      {/* The count and Done stay at the foot of the window however far the pictures scroll, as on every screen of pictures. */}
      <div className="next">
        <span className="say gallery-pictures-count" role="status">
          {pictures ? chosenOfWords(chosen, ready.length) : 'Looking at this collection…'}
        </span>
        <button className="primary big" onClick={done}>
          Done
        </button>
      </div>
      {pictures && at >= 0 && (
        <Viewer
          item={{
            key: pictures[at].id,
            name: pictures[at].name,
            isVideo: pictures[at].video,
            where: name,
          }}
          small={() => api.preview(pictures[at].id)}
          large={() => api.closerLook(pictures[at].id)}
          place={`${thousands(at + 1)} of ${thousands(pictures.length)}`}
          actions={
            pictures[at].ready ? (
              <button
                className="button"
                role="switch"
                aria-checked={ticked.has(pictures[at].id)}
                onClick={() => toggle(pictures[at])}
              >
                {ticked.has(pictures[at].id) ? '✓ In your gallery' : 'Left out'}
              </button>
            ) : (
              <span className="quiet small">{NOT_READY}: it can’t be chosen until a backup sends it.</span>
            )
          }
          onMove={(by) => {
            const next = pictures[at + by]
            if (next) setLooking(next.id)
          }}
          onClose={() => setLooking(null)}
        />
      )}
    </section>
  )
}
