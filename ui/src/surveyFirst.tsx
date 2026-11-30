// Asking about a place Keevoro may not have surveyed yet: the look inside
// a folder and the map of where the space goes are both answered from a
// remembered survey. When there is none, the place is surveyed first (it
// only reads folder listings, so it is quick), with how far it has got and
// a way to stop, and then asked again.
//
// A survey finds every photo and video first, so the suggestions and the
// look inside are ready, then measures the folders Keevoro never looks
// through (system and app folders, its own), so the map shows everything.
// While it measures, stopping loses nothing already found.
//
// A cloud source is not walked but listed, which costs requests, so it is
// never listed by itself: the screen asks first (`ListFirst`), says how far
// the listing has got with Stop (`ListingPanel`), and a listing that is
// stopped or fails keeps nothing, which is said (`ListingEnded`).

import { useEffect, useRef, useState } from 'react'
import type { Backend, SurveyProgress } from './backend'
import { listedSoFar } from './cloudWords'
import { count, files } from './format'
import { LiveMap } from './liveMap'

export type Surveying = { progress: SurveyProgress | null; stopping: boolean }

/**
 * Asks `ask` about `place`, surveying it first when the answer is `null`.
 * `ask` is asked again whenever it changes, so make it with `useCallback`.
 * `answer` is `undefined` until the first answer comes, and keeps the last
 * answer while a new one is asked for, so a screen does not flash.
 * `again` asks afresh whenever it changes. `mapAgain` surveys afresh.
 */
export function useAfterSurvey<T>(
  api: Backend,
  place: string,
  ask: () => Promise<T | null>,
  again: string,
  onProblem: (error: unknown) => void,
  /** A cloud source: never listed until `mapAgain` is called, once the person has agreed to what it costs. */
  cloud = false,
) {
  const [answer, setAnswer] = useState<T | null | undefined>(undefined)
  const [surveying, setSurveying] = useState<Surveying | null>(null)
  const [fresh, setFresh] = useState(0)
  // How the last listing of a cloud source ended, when it did not finish.
  const [ended, setEnded] = useState<ListingEnd | null>(null)
  // Map again: survey before asking, even though a survey is remembered.
  const resurvey = useRef(false)

  useEffect(() => {
    let current = true
    const unhear = api.onSurvey((progress) => {
      // The top of the map comes twice a second; between, the last is kept.
      if (current) setSurveying((s) => s && { ...s, progress: { ...progress, top: progress.top ?? s.progress?.top } })
    })
    const survey = async () => {
      setSurveying({ progress: null, stopping: false })
      setEnded(null)
      const found = await api.surveyPlace(place, cloud)
      if (cloud && current && (found.failed || found.stopped)) setEnded({ failed: found.failed, stopped: found.stopped })
    }
    const first = resurvey.current ? survey().then(() => ask()) : ask()
    resurvey.current = false
    first
      .then(async (found) => {
        // Cloud storage is listed only when the person says so.
        if (found !== null || !current || cloud) return found
        await survey()
        return ask()
      })
      .then((found) => {
        if (!current) return
        setSurveying(null)
        setAnswer(found)
      })
      .catch((error) => {
        if (!current) return
        setSurveying(null)
        onProblem(error)
      })
    return () => {
      current = false
      unhear()
    }
  }, [api, place, ask, again, fresh, onProblem, cloud])

  const stop = () => {
    setSurveying((s) => s && { ...s, stopping: true })
    api.stopSurvey().catch(onProblem)
  }
  const mapAgain = () => {
    resurvey.current = true
    setFresh((n) => n + 1)
  }
  return { answer, surveying, stop, mapAgain, ended }
}

/** How a listing of a cloud source ended, when it did not finish: stopped, or failed and why. */
export type ListingEnd = { failed?: string; stopped?: boolean }

/** How far a survey of `name` has got, with a way to stop it. */
export function SurveyingPanel(props: { name: string; surveying: Surveying; onStop: () => void }) {
  const { progress, stopping } = props.surveying
  return (
    <div className="panel searching">
      <span className="spinner" aria-hidden />
      <h2>Finding what is in {props.name}…</h2>
      <p className="big-count" role="status">
        {progress ? files(progress.photos, progress.videos, progress.others ?? 0) : 'Starting…'}
      </p>
      <p className="quiet">
        spotted so far, by name. Only the list of what is in each folder is read; no file is opened, and nothing is
        changed.
      </p>
      <LiveMap name={props.name} top={progress?.top} />
      {progress?.sizing && (
        <p className="quiet">
          Every photo and video is found. Now measuring the rest, such as system and app folders, so you can see what
          takes the room.
        </p>
      )}
      {progress && (
        <p className="quiet small doing" aria-live="off">
          Looked at {count(progress.files, 'file')} in {count(progress.folders, 'folder')} so far.
        </p>
      )}
      <p className="choices stop">
        <button disabled={stopping} onClick={props.onStop}>
          {stopping ? 'Stopping…' : progress?.sizing ? 'Show it now' : 'Stop and show what was found'}
        </button>
      </p>
    </div>
  )
}

/**
 * Asked before a cloud source is listed: what it costs, in one sentence,
 * and the choice to go ahead or not. Opening the screen again later costs
 * nothing, since the list is remembered.
 */
export function ListFirst(props: {
  name: string
  /** What listing it costs, in one sentence. */
  cost: string
  /** It has been listed before, and this lists it again. */
  again?: boolean
  onList: () => void
  onNotNow: () => void
}) {
  return (
    <div className="cloud-cost list-first" role="region" aria-label={props.again ? 'List it again?' : 'List it first?'}>
      <b>{props.again ? `List ${props.name} again?` : `Keevoro needs a list of what is in ${props.name}`}</b>
      <p>{props.cost}</p>
      <p className="quiet small">
        Only names, sizes and dates are listed: nothing is downloaded or changed. Keevoro remembers the list, so opening
        this again costs nothing.
      </p>
      <p className="choices">
        <button className="primary" onClick={props.onList}>
          {props.again ? 'List it again' : 'List it'}
        </button>
        <button onClick={props.onNotNow}>Not now</button>
      </p>
    </div>
  )
}

/** How far the listing of a cloud source has got, with Stop. */
export function ListingPanel(props: { name: string; surveying: Surveying; onStop: () => void }) {
  const { progress, stopping } = props.surveying
  return (
    <div className="panel searching">
      <span className="spinner" aria-hidden />
      <h2>Listing {props.name}…</h2>
      <p className="big-count" role="status">
        {progress ? listedSoFar(progress.files) : 'Starting…'}
      </p>
      <p className="quiet">Only names, sizes and dates are listed, about a thousand at a time. Nothing is downloaded or changed.</p>
      <p className="choices stop">
        <button disabled={stopping} onClick={props.onStop}>
          {stopping ? 'Stopping…' : 'Stop'}
        </button>
      </p>
      <p className="quiet small">Stopping keeps nothing from this listing, so part of it is never shown as if it were all.</p>
    </div>
  )
}

/** What is said when a listing of a cloud source did not finish. */
export function ListingEnded(props: { ended: ListingEnd | null; kept: boolean }) {
  const { ended } = props
  if (!ended) return null
  const after = props.kept ? 'The list from before is still shown.' : 'Nothing is shown until it is listed in full.'
  return ended.failed ? (
    <p className="refused" role="alert">
      {ended.failed} {after}
    </p>
  ) : (
    <p className="quiet" role="status">
      Stopped. Nothing from that listing was kept. {after}
    </p>
  )
}
