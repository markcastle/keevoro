// Settings, Advanced, at its foot and on its own: putting Keevoro back as
// it was when first installed. Resetting asks first, in the page, and says
// exactly what it does and does not do.
//
// A gallery still up is the one thing a reset would put out of Keevoro's
// reach for good: afterwards it could never take it down. So the question
// first asks Keevoro which galleries it last left up (from what it keeps,
// without reaching Cloudflare), and with any, says so by name and offers to
// take them down first. If that fails, nothing is reset.

import { useEffect, useRef, useState } from 'react'
import type { AppState, Backend, GalleriesOnReset, LiveGallery } from '../backend'
import { chooseTheme } from '../theme'
import { Group, Row, RowButton } from './parts'

/** Where the question stands. */
type Asking =
  | { at: 'closed' }
  /** Finding out whether any gallery is up, a moment at most. */
  | { at: 'looking' }
  | { at: 'asking'; live: LiveGallery[] }
  | { at: 'taking down'; live: LiveGallery[] }
  /** Taking down didn't work, so nothing was reset. */
  | { at: 'not taken down'; live: LiveGallery[]; why: string }
  | { at: 'resetting'; live: LiveGallery[] }

const it = (live: LiveGallery[]) => (live.length === 1 ? 'it' : 'them')

/** "your gallery for Family photos", or "your 2 galleries". */
const yourGalleries = (live: LiveGallery[]) =>
  live.length === 1 ? `your gallery for ${live[0].backup}` : `your ${live.length} galleries`

/** The by-hand sentence, with the Worker's name set apart so it can be read and copied exactly. */
function ByHand({ gallery }: { gallery: LiveGallery }) {
  const [before, ...after] = gallery.byHand.split(gallery.worker)
  if (after.length === 0) return <p className="quiet small">{gallery.byHand}</p>
  return (
    <p className="quiet small">
      {before}
      <code>{gallery.worker}</code>
      {after.join(gallery.worker)}
    </p>
  )
}

export function ResetGroup(props: {
  api: Backend
  state: AppState
  /** Called after a reset, with the app as it is when first installed. */
  onReset: (state: AppState) => void
  onProblem: (error: unknown) => void
}) {
  const { api, onProblem } = props
  const [asking, setAsking] = useState<Asking>({ at: 'closed' })
  const firstChoice = useRef<HTMLButtonElement>(null)
  const backups = props.state.backups.length

  const open = () => {
    setAsking({ at: 'looking' })
    // A list that can't be read is no reason to keep someone from starting
    // again: Keevoro could take nothing down from it either.
    api
      .liveGalleries()
      .catch(() => [] as LiveGallery[])
      .then((live) => setAsking({ at: 'asking', live }))
  }

  // With a gallery up, the keyboard starts on the safest way forward, and
  // on Try again after a failure. Without one the question is as it always
  // was, and nothing destructive is put under the keyboard.
  const anyLive = asking.at !== 'closed' && asking.at !== 'looking' && asking.live.length > 0
  useEffect(() => {
    if (anyLive && (asking.at === 'asking' || asking.at === 'not taken down')) firstChoice.current?.focus()
  }, [asking.at, anyLive])

  const reset = (live: LiveGallery[], galleries?: GalleriesOnReset) => {
    setAsking({
      at: galleries === 'takeDown' ? 'taking down' : 'resetting',
      live,
    })
    api
      .resetEverything(galleries)
      .then((s) => {
        chooseTheme('system')
        props.onReset(s)
      })
      .catch((e: unknown) => {
        if (galleries !== 'takeDown') {
          setAsking({ at: 'closed' })
          onProblem(e)
          return
        }
        const why = e instanceof Error ? e.message : String(e)
        // One may have gone down before another failed: ask again which are up.
        api
          .liveGalleries()
          .catch(() => live)
          .then((still) =>
            still.length === 0
              ? setAsking({ at: 'asking', live: [] })
              : setAsking({ at: 'not taken down', live: still, why }),
          )
      })
  }

  const cancel = () => setAsking({ at: 'closed' })
  const live = asking.at === 'closed' || asking.at === 'looking' ? [] : asking.live
  const working = asking.at === 'taking down' || asking.at === 'resetting'

  return (
    <Group title="Start again" danger className="kv-danger-zone">
      <Row
        id="reset"
        tipAbout="starting again"
        about="Back to how it was when first installed."
        tip="Puts Keevoro back as it was when you first installed it: to clear out a trial run, or before passing the computer on. It says what it removes, and what it does not touch, before it does anything."
        control={
          asking.at === 'closed' && (
            <RowButton danger onClick={open}>
              Reset Keevoro…
            </RowButton>
          )
        }
        below={
          asking.at !== 'closed' &&
          asking.at !== 'looking' && (
            <div
              className={live.length > 0 ? 'resetting with-galleries' : 'resetting'}
              role="alertdialog"
              aria-labelledby="reset-title"
              aria-describedby={live.length > 0 ? 'reset-galleries' : undefined}
              onKeyDown={(e) => {
                if (e.key === 'Escape' && !working) {
                  e.stopPropagation()
                  cancel()
                }
              }}
            >
              <h4 id="reset-title">Reset Keevoro?</h4>
              {live.length > 0 && (
                <div className="reset-galleries" id="reset-galleries">
                  {live.map((g) => (
                    <p key={g.gallery}>
                      Your gallery for <b>{g.backup}</b> is still up at{' '}
                      <span className="reset-address">{g.address}</span>
                    </p>
                  ))}
                  <p>After a reset, Keevoro will no longer be able to take {it(live)} down for you.</p>
                </div>
              )}
              <p>
                <b>This removes:</b> {backups === 1 ? 'your backup' : `all ${backups} of your backups`} from Keevoro,
                with what was found and what you chose to keep; the previews and maps Keevoro made; any storage keys it
                saved; and its list of reports you sent.
                {live.length > 0 && ' And what it kept about your galleries, with your Cloudflare API token.'}
              </p>
              <p>
                <b>This does not touch:</b> anything on your sources, or any photo or video you have already sent
                anywhere. Those stay exactly where they are. Keevoro simply forgets about them.
              </p>
              {asking.at === 'not taken down' && (
                <p className="reset-refused" role="alert">
                  {asking.why}
                </p>
              )}
              {working ? (
                <p className="reset-working" role="status">
                  <span className="spinner" aria-hidden="true" />
                  {asking.at === 'taking down' ? `Taking down ${yourGalleries(live)}, then resetting…` : 'Resetting…'}
                </p>
              ) : live.length === 0 ? (
                <p className="choices">
                  <button type="button" className="danger" onClick={() => reset(live)}>
                    Yes, reset Keevoro
                  </button>
                  <button type="button" className="button" onClick={cancel}>
                    Cancel
                  </button>
                </p>
              ) : (
                <>
                  <p className="choices">
                    <button type="button" className="primary" ref={firstChoice} onClick={() => reset(live, 'takeDown')}>
                      {asking.at === 'not taken down' ? 'Try again' : `Take ${it(live)} down and reset`}
                    </button>
                    <button type="button" className="button" onClick={() => reset(live, 'leaveUp')}>
                      Reset and leave {it(live)} up
                    </button>
                    <button type="button" className="button" onClick={cancel}>
                      Cancel
                    </button>
                  </p>
                  {live.map((g) => (
                    <ByHand key={g.gallery} gallery={g} />
                  ))}
                </>
              )}
            </div>
          )
        }
      />
    </Group>
  )
}
