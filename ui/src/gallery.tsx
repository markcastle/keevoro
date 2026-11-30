// Share a gallery: one calm page for putting pictures from a backup in
// Cloudflare R2 on a web page of their own, opened from the backup screen.
//
// It reads top to bottom in the order a person decides: what to show, how
// it looks, who can see it, whether originals may be downloaded, what it
// may cost, the Cloudflare token, and Publish. There is no wizard: every
// part is a short heading and its control, and the Publish button says
// what pressing it will do, or why it can't be pressed yet, beside it.
//
// Keevoro does the work (`gallery.look`, `gallery.publish` and the rest in
// backend.ts); nothing here decides what is shown. The words a choice
// comes to are made in galleryWords.ts, which is tested by itself. The
// token is typed into a password box, kept in the keychain and never
// shown again, and a gallery's password is never kept at all.

import { useEffect, useId, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import type {
  Backend,
  ChosenCollection,
  GalleryEvent,
  GalleryLook,
  GalleryTemplate,
  PublishGalleryRequest,
  TemplateSetting,
} from './backend'
import {
  choicesDiffer,
  chosenSummary,
  countsWords,
  endWords,
  leftAsItWas,
  newSince,
  newSinceWords,
  notReadyWords,
  pictures,
  publishLabel,
  stepWords,
  whatIsChosen,
  whyNotYet,
} from './galleryWords'
import type { GalleryChoices } from './galleryWords'
import { BY_HAND_SAID, byHand, sameTicks, someOfWords, tickedIn, withTicks } from './galleryChoice'
import { ChoosePictures } from './galleryPictures'
import { Toggle } from './toggle'

/** Where Cloudflare's dashboard makes API tokens. */
const TOKEN_PAGE = 'https://dash.cloudflare.com/profile/api-tokens'

/** How long "Copied" is said before the button says "Copy link" again. */
const COPIED_FOR = 2000

/** A moment, in seconds since 1970, as "29 November at 14:20". */
const when = (seconds: number) => {
  const at = new Date(seconds * 1000)
  return `${at.toLocaleDateString('en-GB', { day: 'numeric', month: 'long' })} at ${at.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}`
}

/** Puts words on the clipboard, by the browser's own way or, where that is refused, the older one. */
async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text)
    return
  } catch {
    // Some windows refuse the newer way; the older one still works there.
  }
  const box = document.createElement('textarea')
  box.value = text
  box.setAttribute('readonly', '')
  box.style.position = 'fixed'
  box.style.opacity = '0'
  document.body.appendChild(box)
  box.select()
  const copied = document.execCommand('copy')
  box.remove()
  if (!copied) throw new Error('Keevoro couldn’t copy the link. Select it and copy it yourself.')
}

/** The choices a new gallery starts with, or the ones it was last published with. */
function startingChoices(look: GalleryLook, templates: GalleryTemplate[], name: string): GalleryChoices {
  const before = look.published
  const template = before?.template ?? look.template
  const defaults = Object.fromEntries(
    (templates.find((t) => t.id === template)?.settings ?? []).map((s) => [s.name, s.default]),
  )
  return {
    chosen: before?.chosen.map((c) => ({ ...c })) ?? [],
    title: before?.title ?? name,
    template,
    templateSettings: { ...defaults, ...(before?.templateSettings ?? {}) },
    who: before?.who ?? 'link',
    password: '',
    originals: before?.originals ?? false,
  }
}

/** Publishing as it goes: each step's words by how many were done when it began, and the latest event. */
type Publishing = { steps: string[]; latest: GalleryEvent; furthest: number; wasLive: boolean }

/** How a publish that did not put the gallery up ended. */
type Ended = { event: GalleryEvent; wasLive: boolean; furthest: number }

export function GalleryScreen(props: {
  api: Backend
  /** The backup's name, which a new gallery's title starts as. */
  name: string
  onBack: () => void
  /** Opens the form that adds Cloudflare R2 as another place this backup goes. */
  onAddR2: () => void
  /** Opens Settings at a row: previews for a gallery. */
  onSettings: (row: string) => void
  onProblem: (error: unknown) => void
}) {
  const { api, onProblem } = props
  const [look, setLook] = useState<GalleryLook | null>(null)
  const [templates, setTemplates] = useState<GalleryTemplate[] | null>(null)
  const [choices, setChoices] = useState<GalleryChoices | null>(null)
  const [leaveOut, setLeaveOut] = useState(false)
  const [showPassword, setShowPassword] = useState(false)
  // The token being typed, whether its box is open over a saved one, and
  // what Keevoro or Cloudflare said about it.
  const [token, setToken] = useState('')
  const [replacing, setReplacing] = useState(false)
  const [tokenSaid, setTokenSaid] = useState<string | null>(null)
  const [savingToken, setSavingToken] = useState(false)
  const [howOpen, setHowOpen] = useState(false)
  const [publishing, setPublishing] = useState<Publishing | null>(null)
  const [stopping, setStopping] = useState(false)
  const [ended, setEnded] = useState<Ended | null>(null)
  const [refused, setRefused] = useState<string | null>(null)
  const [takingDown, setTakingDown] = useState<'asking' | 'doing' | null>(null)
  const [takenDown, setTakenDown] = useState<string[] | null>(null)
  const [copied, setCopied] = useState(false)
  const [stillUp, setStillUp] = useState<string | null>(null)
  // The collection whose pictures are being chosen, on a page of its own.
  const [choosing, setChoosing] = useState<string | null>(null)
  const chooseButtons = useRef(new Map<string, HTMLButtonElement>())
  const backTo = useRef<string | null>(null)
  const liveHeading = useRef<HTMLHeadingElement>(null)
  const downHeading = useRef<HTMLHeadingElement>(null)
  const stopButton = useRef<HTMLButtonElement>(null)
  const tryAgain = useRef<HTMLButtonElement>(null)
  const tokenBox = useRef<HTMLInputElement>(null)
  const focusNext = useRef<'live' | 'down' | 'stop' | 'tryAgain' | 'token' | null>(null)
  const ids = useId()

  const reload = () =>
    api
      .galleryLook()
      .then(setLook)
      .catch(onProblem)

  useEffect(() => {
    let open = true
    Promise.all([api.galleryLook(), api.galleryTemplates()])
      .then(([seen, looks]) => {
        if (!open) return
        setLook(seen)
        setTemplates(looks)
        setChoices(startingChoices(seen, looks, props.name))
      })
      .catch(onProblem)
    return () => {
      open = false
    }
    // Asked once, as the screen opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api])

  // Each step as it is heard, and how it ended. A publish started before
  // this screen was last open is picked up from its next step.
  const wasLive = useRef(false)
  const progress = useRef<Publishing | null>(null)
  const track = (next: Publishing | null) => {
    progress.current = next
    setPublishing(next)
  }
  useEffect(
    () =>
      api.onGallery((event) => {
        const now = progress.current
        if (!event.finished) {
          const steps = [...(now?.steps ?? [])]
          steps[event.done] = event.step
          track({
            steps,
            latest: event,
            furthest: Math.max(now?.furthest ?? 0, event.done),
            wasLive: now?.wasLive ?? wasLive.current,
          })
          return
        }
        track(null)
        setStopping(false)
        if (event.address) {
          setEnded(null)
          setTakenDown(null)
          focusNext.current = 'live'
          setChoices((c) => (c ? { ...c, password: '' } : c))
        } else {
          setEnded({ event, wasLive: now?.wasLive ?? wasLive.current, furthest: now?.furthest ?? 0 })
          if (event.problemAbout === 'token') {
            setReplacing(true)
            // What Cloudflare said is shown once, under Publish; here, only what to do.
            setTokenSaid('Cloudflare refused this token. Paste a new one, or check the one you have with “How to make one” below.')
            focusNext.current = 'token'
          } else {
            focusNext.current = 'tryAgain'
          }
        }
        void reload()
      }),
    // Listened to for as long as the screen is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api],
  )

  // Back from choosing pictures, the focus is on the row's button again.
  useEffect(() => {
    if (choosing || !backTo.current) return
    const button = chooseButtons.current.get(backTo.current)
    backTo.current = null
    button?.focus()
    button?.scrollIntoView({ block: 'center' })
  })

  // The focus goes where the person will look next, once it is drawn.
  useEffect(() => {
    const next = focusNext.current
    if (!next) return
    const target = {
      live: liveHeading.current,
      down: downHeading.current,
      stop: stopButton.current,
      tryAgain: tryAgain.current,
      token: tokenBox.current,
    }[next]
    if (!target) return
    focusNext.current = null
    target.focus()
    target.scrollIntoView({ block: 'center' })
  })

  const back = (
    <button className="link back" onClick={props.onBack}>
      ‹ Back
    </button>
  )
  const header = (
    <header>
      {back}
      <h1>Share a gallery</h1>
      <p className="status">
        Put pictures you choose from this backup on a web page of their own, with an address you can share. Your backup
        stays private: visitors reach only what you choose.
      </p>
    </header>
  )

  if (!look || !templates || !choices) {
    return (
      <section className="gallery-screen">
        {header}
        <p className="quiet" role="status">
          Looking at your backup…
        </p>
      </section>
    )
  }

  if (!look.suits) {
    return (
      <section className="gallery-screen">
        {header}
        <div className="panel gallery-not-suited">
          <p>{look.notSuited ?? 'Galleries need a backup to Cloudflare R2 for now.'}</p>
          <p className="quiet">
            Add Cloudflare R2 as another place this backup goes, back up, and then come back here to share a gallery.
          </p>
          <button className="primary" onClick={props.onAddR2}>
            Add Cloudflare R2
          </button>
        </div>
      </section>
    )
  }

  const published = look.published
  const live = !!published?.live && !!published.address
  const everPublished = !!published?.publishedAt
  const template = templates.find((t) => t.id === choices.template) ?? templates[0]
  const picked = whatIsChosen(look.collections, choices.chosen)
  const unready = picked.notReady
  const shown = picked.shown
  const changed = published ? choicesDiffer(published, choices) : true
  const passwordSet = published?.who === 'password' && everPublished
  const why = whyNotYet({
    tokenSaved: look.tokenSaved,
    chosen: picked.collections,
    shown,
    unready,
    leaveOut,
    title: choices.title,
    who: choices.who,
    password: choices.password,
    passwordSet,
  })
  const added = published ? newSince(look.collections, published) : 0
  const busy = publishing !== null || takingDown === 'doing'
  const set = (change: Partial<GalleryChoices>) => setChoices({ ...choices, ...change })
  const isChosen = (id: string) => choices.chosen.some((c) => c.collection === id)
  const choose = (id: string, on: boolean) =>
    set({
      chosen: on
        ? [...choices.chosen, { collection: id } as ChosenCollection]
        : choices.chosen.filter((c) => c.collection !== id),
    })
  const allChosen = look.collections.length > 0 && look.collections.every((c) => isChosen(c.id))

  const inChooser = choosing ? look.collections.find((c) => c.id === choosing) : undefined
  if (inChooser) {
    const before = tickedIn(inChooser, choices.chosen)
    return (
      <ChoosePictures
        api={api}
        collection={inChooser}
        ticked={before}
        onDone={(ticked) => {
          // Only a change is put in, so opening and closing alone changes nothing.
          if (!sameTicks(before, ticked)) set({ chosen: withTicks(choices.chosen, inChooser, ticked) })
          backTo.current = inChooser.id
          setChoosing(null)
        }}
        onProblem={onProblem}
      />
    )
  }

  const publish = () => {
    setRefused(null)
    setEnded(null)
    setStillUp(null)
    wasLive.current = live
    const request: PublishGalleryRequest = {
      chosen: choices.chosen,
      title: choices.title.trim(),
      template: choices.template,
      templateSettings: choices.templateSettings,
      who: choices.who,
      originals: choices.originals,
      ...(choices.who === 'password' && choices.password !== '' ? { password: choices.password } : {}),
      ...(unready > 0 ? { leaveOutUnready: leaveOut } : {}),
    }
    track({
      steps: [],
      latest: { gallery: '', step: 'Getting the Cloudflare gallery ready', done: 0, total: 7, finished: false },
      furthest: 0,
      wasLive: live,
    })
    focusNext.current = 'stop'
    api.publishGallery(request).catch((error) => {
      track(null)
      setRefused(error instanceof Error ? error.message : String(error))
    })
  }

  const saveToken = () => {
    setSavingToken(true)
    setTokenSaid(null)
    api
      .saveGalleryKey({ token })
      .then(() => {
        setToken('')
        setReplacing(false)
        setHowOpen(false)
        return reload()
      })
      .catch((error) => setTokenSaid(error instanceof Error ? error.message : String(error)))
      .finally(() => setSavingToken(false))
  }

  const forgetToken = () =>
    api
      .saveGalleryKey({ forget: true })
      .then(() => {
        setToken('')
        setReplacing(false)
        setTokenSaid(null)
        return reload()
      })
      .catch(onProblem)

  const takeDown = () => {
    setTakingDown('doing')
    api
      .takeDownGallery()
      .then((down) => {
        setTakenDown(down.said)
        setStillUp(null)
        focusNext.current = 'down'
        return reload()
      })
      .catch(onProblem)
      .finally(() => setTakingDown(null))
  }

  const askStillUp = () =>
    api
      .galleryStatus()
      .then((status) => {
        // The address is in view already, so it is not said again.
        setStillUp(status.live ? 'Checked just now: it’s up.' : status.said)
        if (!status.live) void reload()
      })
      .catch((error) => setStillUp(error instanceof Error ? error.message : String(error)))

  const tokenOpen = !look.tokenSaved || replacing

  return (
    <section className="gallery-screen">
      {header}

      {live && published?.address && (
        <div className="panel gallery-live" aria-labelledby={`${ids}-live`}>
          <h2 id={`${ids}-live`} tabIndex={-1} ref={liveHeading}>
            Your gallery is up
          </h2>
          <p className="gallery-address where" id={`${ids}-address`}>
            {published.address}
          </p>
          <div className="choices">
            <button
              className="button"
              onClick={() =>
                copyText(published.address ?? '')
                  .then(() => {
                    setCopied(true)
                    window.setTimeout(() => setCopied(false), COPIED_FOR)
                  })
                  .catch(onProblem)
              }
              aria-describedby={`${ids}-address`}
            >
              {copied ? 'Copied' : 'Copy link'}
            </button>
            <button className="button" onClick={() => api.openWebPage(published.address ?? '').catch(onProblem)}>
              Open gallery
            </button>
            <button className="link" onClick={askStillUp} disabled={busy}>
              Check it’s still up
            </button>
          </div>
          <p className="quiet">
            {published.publishedAt ? `Published on ${when(published.publishedAt)}: ` : ''}
            {published.said}
          </p>
          {stillUp && (
            <p className="quiet small" role="status">
              {stillUp}
            </p>
          )}
          {added > 0 && (
            <p className="gallery-new">
              <span>{newSinceWords(added)}</span>
              <button className="button small" onClick={publish} disabled={busy || why !== null}>
                Publish
              </button>
            </p>
          )}
          {takingDown === 'asking' ? (
            <div className="gallery-confirm" role="group" aria-labelledby={`${ids}-down-ask`}>
              <p id={`${ids}-down-ask`}>
                <b>Take the gallery down?</b> Its address stops working for everyone you shared it with. Your backup
                isn’t touched, and your choices are kept.
              </p>
              <div className="choices">
                <button className="button danger" onClick={takeDown} autoFocus>
                  Take it down
                </button>
                <button className="button" onClick={() => setTakingDown(null)}>
                  Keep it up
                </button>
              </div>
            </div>
          ) : (
            <p>
              <button
                className="button small"
                onClick={() => setTakingDown('asking')}
                disabled={busy || takingDown === 'doing'}
              >
                {takingDown === 'doing' ? 'Taking it down…' : 'Take it down'}
              </button>
            </p>
          )}
        </div>
      )}

      {!live && takenDown && (
        <div className="panel gallery-down" aria-labelledby={`${ids}-down`}>
          <h2 id={`${ids}-down`} tabIndex={-1} ref={downHeading}>
            Taken down
          </h2>
          {takenDown.map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
      )}
      {!live && !takenDown && published?.takenDownAt && (
        <p className="quiet gallery-was">
          Your gallery was taken down on {when(published.takenDownAt)}. Your choices are kept below, so publishing again
          puts it back at the same address.
        </p>
      )}

      <fieldset className="gallery-form" disabled={busy}>
        <legend className="visually-hidden">Your gallery’s choices</legend>

        <Part id={`${ids}-what`} title="What to show">
          <div className="gallery-part-head">
            <p className="quiet">Nothing is shown unless you choose it.</p>
            {look.collections.length > 1 && (
              <button
                type="button"
                className="link"
                onClick={() => set({ chosen: allChosen ? [] : look.collections.map((c) => ({ collection: c.id })) })}
              >
                {allChosen ? 'Choose none' : 'Choose all'}
              </button>
            )}
          </div>
          {!look.previews && (
            <div className="gallery-note">
              <p>
                This backup sends your originals alone, with no previews, so a gallery has nothing to show. Switch on
                previews, then back up again.
              </p>
              <button type="button" className="button small" onClick={() => props.onSettings('previews')}>
                Switch on previews
              </button>
            </div>
          )}
          {look.collections.length === 0 ? (
            <p>Nothing in this backup has reached your bucket with a preview yet. Back up first, then come back.</p>
          ) : (
            <ul className="gallery-collections" aria-label="Collections">
              {look.collections.map((c) => {
                const some = byHand(c, choices.chosen)
                return (
                  <li key={c.id}>
                    <label>
                      <input type="checkbox" checked={isChosen(c.id)} onChange={(e) => choose(c.id, e.target.checked)} />
                      <span className="gallery-collection-name">
                        <b>{c.title}</b>
                        {c.within && c.within.length > 0 && <span className="quiet small"> in {c.within.join(', ')}</span>}
                      </span>
                      <span className="gallery-collection-counts quiet">
                        {some ? someOfWords(tickedIn(c, choices.chosen).length, c.pictures.length) : countsWords(c.photos, c.videos)}
                      </span>
                    </label>
                    {isChosen(c.id) && c.pictures.length > 0 && (
                      <p className="gallery-collection-more small">
                        <button
                          type="button"
                          className="link"
                          ref={(button) => {
                            if (button) chooseButtons.current.set(c.id, button)
                            else chooseButtons.current.delete(c.id)
                          }}
                          aria-label={`Choose pictures from ${c.title}`}
                          onClick={() => setChoosing(c.id)}
                        >
                          Choose pictures
                        </button>
                      </p>
                    )}
                    {some && <p className="gallery-collection-more quiet small">{BY_HAND_SAID}</p>}
                    {c.notReady > 0 && <p className="gallery-not-ready small">{notReadyWords(c.notReady)}</p>}
                  </li>
                )
              })}
            </ul>
          )}
          {look.notSent > 0 && (
            <p className="quiet small">
              {pictures(look.notSent)} you are keeping {look.notSent === 1 ? 'hasn’t' : 'haven’t'} been backed up to
              your bucket yet, so {look.notSent === 1 ? 'it isn’t' : 'they aren’t'} listed. Back up to send{' '}
              {look.notSent === 1 ? 'it' : 'them'}.
            </p>
          )}
          {unready > 0 && (
            <div className="gallery-question">
              <p>
                {pictures(unready)} you chose {unready === 1 ? 'has' : 'have'} no preview in your bucket yet, so the
                gallery can’t show {unready === 1 ? 'it' : 'them'}. Back up again to send{' '}
                {unready === 1 ? 'its preview' : 'their previews'}, or publish without {unready === 1 ? 'it' : 'them'}{' '}
                for now.
              </p>
              <label className="gallery-tick">
                <input type="checkbox" checked={leaveOut} onChange={(e) => setLeaveOut(e.target.checked)} />
                <span>Publish without them for now</span>
              </label>
            </div>
          )}
        </Part>

        <Part id={`${ids}-looks`} title="How it looks">
          <div className="template-tiles" role="radiogroup" aria-label="Look">
            {templates.map((t) => (
              <label key={t.id} className={t.id === choices.template ? 'template-tile on' : 'template-tile'}>
                <input
                  type="radio"
                  className="visually-hidden"
                  name={`${ids}-template`}
                  checked={t.id === choices.template}
                  disabled={!!t.problem}
                  onChange={() => set({ template: t.id })}
                />
                {t.preview ? <img src={t.preview} alt="" /> : <span className="template-blank" aria-hidden="true" />}
                <span className="template-name">
                  <b>{t.name}</b>
                  {t.id === choices.template && <span className="badge safe">Chosen</span>}
                </span>
                <span className="quiet small">{t.problem ?? t.purpose}</span>
              </label>
            ))}
          </div>
          <div className="gallery-fields">
            <label className="gallery-field-name" htmlFor={`${ids}-title`}>
              Title
            </label>
            <div className="gallery-field-control">
              <input
                id={`${ids}-title`}
                value={choices.title}
                maxLength={80}
                onChange={(e) => set({ title: e.target.value })}
              />
            </div>
            {template?.settings.map((setting) => (
              <SettingField
                key={setting.name}
                id={`${ids}-setting-${setting.name}`}
                setting={setting}
                value={choices.templateSettings[setting.name] ?? setting.default}
                onChange={(value) => set({ templateSettings: { ...choices.templateSettings, [setting.name]: value } })}
              />
            ))}
          </div>
        </Part>

        <Part id={`${ids}-who`} title="Who can see it">
          <div className="gallery-radios">
            <label className="gallery-radio">
              <input
                type="radio"
                name={`${ids}-who-choice`}
                checked={choices.who === 'link'}
                onChange={() => set({ who: 'link', password: '' })}
              />
              <span>
                <b>Anyone with the link</b>
                <span className="quiet small">
                  The address ends in a long random part nobody can guess. Anyone you give it to can pass it on.
                </span>
              </span>
            </label>
            <label className="gallery-radio">
              <input
                type="radio"
                name={`${ids}-who-choice`}
                checked={choices.who === 'password'}
                onChange={() => set({ who: 'password' })}
              />
              <span>
                <b>People with a password</b>
                <span className="quiet small">Visitors need the link and a password you give them.</span>
              </span>
            </label>
            {choices.who === 'password' && (
              <div className="gallery-password">
                <label htmlFor={`${ids}-password`}>{passwordSet ? 'New password (only to change it)' : 'Password'}</label>
                <span className="gallery-password-box">
                  <input
                    id={`${ids}-password`}
                    type={showPassword ? 'text' : 'password'}
                    value={choices.password}
                    autoComplete="new-password"
                    spellCheck={false}
                    aria-describedby={`${ids}-password-about`}
                    onChange={(e) => set({ password: e.target.value })}
                  />
                  <button
                    type="button"
                    className="button small"
                    aria-pressed={showPassword}
                    aria-label={showPassword ? 'Hide the password' : 'Show the password'}
                    onClick={() => setShowPassword(!showPassword)}
                  >
                    {showPassword ? 'Hide' : 'Show'}
                  </button>
                </span>
                <span className="quiet small" id={`${ids}-password-about`}>
                  At least 8 characters: a few ordinary words together are easy to share and hard to guess. Keevoro
                  keeps only a scrambled form of it, never the password itself, so it can’t show it to you again.
                  {passwordSet && ' A new one signs everyone out.'}
                </span>
              </div>
            )}
            <label className="gallery-radio later">
              <input type="radio" name={`${ids}-who-choice`} disabled checked={false} onChange={() => {}} />
              <span>
                <b>Only people I name</b>
                <span className="quiet small">Coming later: each visitor will prove their email address.</span>
              </span>
            </label>
          </div>
        </Part>

        <Part id={`${ids}-originals`} title="Originals">
          <Toggle
            on={choices.originals}
            label="Visitors can download the original"
            onChange={(on) => set({ originals: on })}
          />
          <p className="quiet small gallery-under-toggle">
            Originals are the full-size files, and include where and when each picture was taken, if the camera recorded
            it. The previews visitors see carry none of that.
          </p>
        </Part>

        {!everPublished && look.cost.length > 0 && (
          <Part id={`${ids}-cost`} title="What it may cost">
            <ul className="gallery-cost">
              {look.cost.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
            <p>
              <button type="button" className="link" onClick={() => api.openWebPage(look.pricing).catch(onProblem)}>
                Cloudflare’s prices
              </button>
            </p>
          </Part>
        )}

        <Part id={`${ids}-cloudflare`} title="Cloudflare">
          {tokenOpen ? (
            <div className="gallery-token">
              <p className="quiet">
                Keevoro needs a Cloudflare API token to make the gallery in your account. It is kept in your computer’s
                keychain and never shown again.
              </p>
              {tokenSaid && (
                <p className="refused" role="alert">
                  {tokenSaid}
                </p>
              )}
              <label htmlFor={`${ids}-token`}>Cloudflare API token</label>
              <span className="gallery-token-box">
                <input
                  id={`${ids}-token`}
                  ref={tokenBox}
                  type="password"
                  value={token}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(e) => setToken(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && token.trim() !== '') {
                      e.preventDefault()
                      saveToken()
                    }
                  }}
                />
                <button type="button" className="button" onClick={saveToken} disabled={token.trim() === '' || savingToken}>
                  {savingToken ? 'Saving…' : 'Save'}
                </button>
                {replacing && (
                  <button
                    type="button"
                    className="button"
                    onClick={() => {
                      setReplacing(false)
                      setToken('')
                      setTokenSaid(null)
                    }}
                  >
                    Cancel
                  </button>
                )}
              </span>
              <button
                type="button"
                className="link gallery-how"
                aria-expanded={howOpen}
                aria-controls={`${ids}-how`}
                onClick={() => setHowOpen(!howOpen)}
              >
                {howOpen ? '▾' : '▸'} How to make one
              </button>
              {howOpen && (
                <div className="gallery-how-steps" id={`${ids}-how`}>
                  <ol>
                    <li>In Cloudflare’s dashboard, open API Tokens and choose Create Token, then Custom token.</li>
                    <li>
                      Under Permissions, add two: <b>Account, Workers Scripts, Edit</b> and{' '}
                      <b>Account, Workers R2 Storage, Read</b>.
                    </li>
                    <li>Under Account Resources, choose the account your backup is in. Leave Zone Resources as it is.</li>
                    <li>Create the token, copy it, and paste it in the box above.</li>
                  </ol>
                  <p className="quiet small">
                    It lets Keevoro make the gallery’s Worker and check your bucket is there. It can’t change or delete
                    anything in your bucket.
                  </p>
                  <button type="button" className="button small" onClick={() => api.openWebPage(TOKEN_PAGE).catch(onProblem)}>
                    Open Cloudflare’s token page
                  </button>
                </div>
              )}
            </div>
          ) : (
            <div className="gallery-token-saved">
              <span className="saved">
                <span className="tick-mark" aria-hidden="true">
                  ✓
                </span>{' '}
                Your Cloudflare API token is saved in your computer’s keychain.
              </span>
              <span className="choices">
                <button
                  type="button"
                  className="button small"
                  onClick={() => {
                    setReplacing(true)
                    focusNext.current = 'token'
                  }}
                >
                  Replace
                </button>
                <button type="button" className="button small" onClick={forgetToken}>
                  Forget
                </button>
              </span>
            </div>
          )}
        </Part>
      </fieldset>

      <section className="gallery-part gallery-publish" aria-labelledby={`${ids}-publish`}>
        <h2 id={`${ids}-publish`}>{live ? 'Publish changes' : 'Publish'}</h2>
        {publishing ? (
          <div className="speed gallery-progress">
            <progress value={publishing.latest.done} max={publishing.latest.total} aria-label="How far publishing is" />
            <p role="status">{stopping ? 'Stopping after this step…' : stepWords(publishing.latest)}</p>
            {publishing.steps.some(Boolean) && (
              <ol className="stages" aria-label="What publishing does">
                {publishing.steps.map(
                  (step, at) =>
                    step && (
                      <li key={at} className={at < publishing.latest.done ? 'is-done' : 'is-now'}>
                        <span className="mark" aria-hidden="true" />
                        <span>
                          <span className="visually-hidden">{at < publishing.latest.done ? 'Done: ' : 'Under way: '}</span>
                          {step}
                        </span>
                      </li>
                    ),
                )}
              </ol>
            )}
            <button
              className="button"
              ref={stopButton}
              disabled={stopping}
              onClick={() => {
                setStopping(true)
                api.stopPublishing().catch(onProblem)
              }}
            >
              Stop
            </button>
          </div>
        ) : (
          <>
            {ended && (
              <div className="gallery-ended" role="alert">
                <p className={ended.event.stopped ? 'gallery-stopped' : 'refused'}>{endWords(ended.event)}</p>
                {leftAsItWas(ended.wasLive, ended.furthest).map((line) => (
                  <p key={line} className="quiet">
                    {line}
                  </p>
                ))}
              </div>
            )}
            {!everPublished && <p className="gallery-summary">{chosenSummary(look.collections, choices.chosen, choices.who)}</p>}
            {live && !changed && !ended ? (
              <p className="quiet">Your gallery shows these choices. Change anything above to publish again.</p>
            ) : (
              <div className="gallery-go">
                <button
                  className="primary big"
                  ref={tryAgain}
                  onClick={publish}
                  disabled={why !== null}
                  aria-describedby={why ? `${ids}-why` : undefined}
                >
                  {ended ? 'Try again' : publishLabel(shown, live, changed)}
                </button>
                {why && (
                  <span className="quiet small gallery-why" id={`${ids}-why`}>
                    {why}
                  </span>
                )}
              </div>
            )}
            {refused && (
              <p className="refused" role="alert">
                {refused}
              </p>
            )}
          </>
        )}
      </section>
    </section>
  )
}

/** One part of the page: a short heading and what it asks. */
function Part(props: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="gallery-part" aria-labelledby={props.id}>
      <h2 id={props.id}>{props.title}</h2>
      {props.children}
    </section>
  )
}

/** One of a look's own settings, drawn from its data: words, a choice, or a switch. */
function SettingField(props: {
  id: string
  setting: TemplateSetting
  value: string | boolean
  onChange: (value: string | boolean) => void
}) {
  const { id, setting, value } = props
  const name = (
    <span className="gallery-field-name" id={`${id}-name`}>
      {setting.label}
    </span>
  )
  if (setting.kind === 'switch') {
    return (
      <>
        {name}
        <div className="gallery-field-control">
          <button
            type="button"
            className={value === true ? 'kv-switch on' : 'kv-switch'}
            role="switch"
            aria-checked={value === true}
            aria-labelledby={`${id}-name`}
            onClick={() => props.onChange(value !== true)}
          >
            <span className="knob" />
          </button>
        </div>
      </>
    )
  }
  if (setting.kind === 'choice') {
    const choices = setting.choices ?? []
    // A few short choices side by side; a longer list in a menu.
    return (
      <>
        {choices.length <= 3 ? (
          name
        ) : (
          <label className="gallery-field-name" htmlFor={id} id={`${id}-name`}>
            {setting.label}
          </label>
        )}
        <div className="gallery-field-control">
          {choices.length <= 3 ? (
            <div className="segmented" role="radiogroup" aria-labelledby={`${id}-name`}>
              {choices.map((choice) => (
                <button
                  key={choice}
                  type="button"
                  role="radio"
                  aria-checked={value === choice}
                  tabIndex={value === choice ? 0 : -1}
                  onClick={() => props.onChange(choice)}
                  onKeyDown={(e) => {
                    const at = choices.indexOf(String(value))
                    const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0
                    if (!step) return
                    e.preventDefault()
                    const next = (at + step + choices.length) % choices.length
                    props.onChange(choices[next])
                    ;(e.currentTarget.parentElement?.children[next] as HTMLButtonElement | undefined)?.focus()
                  }}
                >
                  {choice}
                </button>
              ))}
            </div>
          ) : (
            <select id={id} value={String(value)} onChange={(e) => props.onChange(e.target.value)}>
              {choices.map((choice) => (
                <option key={choice} value={choice}>
                  {choice}
                </option>
              ))}
            </select>
          )}
        </div>
      </>
    )
  }
  return (
    <>
      <label className="gallery-field-name" htmlFor={id}>
        {setting.label}
      </label>
      <div className="gallery-field-control">
        <input id={id} value={String(value)} onChange={(e) => props.onChange(e.target.value)} />
      </div>
    </>
  )
}
