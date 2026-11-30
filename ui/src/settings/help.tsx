// Help, How do I…: short, plain answers to what people most often want to
// do, each with a button that goes straight to the screen or setting that
// does it. Every answer is true of Keevoro as it is; one that would need a
// "not yet" says so rather than promising.
//
// And Help, Compare cloud storage providers: a few words about Stratus and
// a button that opens the same sheet "Where should they go?" opens.

import { heading } from '../format'
import { useHolds } from '../holds'
import { useEffect, useState } from 'react'
import type { Backend, KeepRunningView } from '../backend'
import { CompareSheet } from '../compare'
import { gigabytesToAsk, sizeSaid } from '../stratus'
import type { SetUp } from '../stratus'
import { Group, Intro, Row, RowButton } from './parts'

/** Where an answer's button goes: a step of the backup, or a row of Settings. */
export type Going =
  | { step: 'find' }
  | { step: 'send'; adding?: boolean }
  | { row: string }
  | { opening: true }
  | { gallery: true }

type Answer = { id: string; said: string; button?: string; going?: Going }

/** Closing the window, said for this computer: where its icon is, or that closing closes Keevoro. */
function whenClosed(view: KeepRunningView | null): string {
  if (!view) return 'Keevoro can keep running by the clock when its window is closed.'
  if (view.tray === 'none' || !view.keepRunning)
    return 'On this computer closing the window closes Keevoro. Open it again the way you opened it the first time.'
  return `Closing the window leaves Keevoro running by the clock. ${view.whereTheIconIs}`
}

export function HowToSection(props: { api: Backend; onGo: (going: Going) => void; onProblem: (error: unknown) => void }) {
  const { api, onProblem } = props
  const [closing, setClosing] = useState<KeepRunningView | null>(null)
  useEffect(() => {
    api.keepRunning().then(setClosing).catch(onProblem)
  }, [api, onProblem])

  // The first step, named as the side band names it for this backup: "Find your music".
  const findStep = `Find your ${heading(useHolds())}`
  const answers: Answer[] = [
    {
      id: 'howSource',
      said: `On ${findStep}, choose a drive, a card or a folder. Keevoro looks through it and adds what it finds to this backup.`,
      button: findStep,
      going: { step: 'find' },
    },
    {
      id: 'howSecondPlace',
      said: 'On the backup screen, choose More, then Add another destination. A photo counts as safe only once it is at every one.',
      button: 'Add another destination',
      going: { step: 'send', adding: true },
    },
    {
      id: 'howByItself',
      said: 'Choose how often in Settings, Backing up by itself. While Keevoro is running, it looks through your sources for anything new and backs it up.',
      button: 'Set a schedule',
      going: { row: 'schedule' },
    },
    {
      id: 'howPluggedIn',
      said: `On ${findStep}, switch on “Back up when this is plugged in” under the drive or card. While Keevoro is running, it backs it up a few seconds after it is plugged in.`,
      button: findStep,
      going: { step: 'find' },
    },
    {
      id: 'howCheck',
      said: 'On the backup screen, “Check they all arrived” looks for every file where it was sent. “Prove every copy…” reads each one back and compares it with its original.',
      button: 'Go to the backup screen',
      going: { step: 'send' },
    },
    {
      id: 'howGallery',
      said: 'For a backup to Cloudflare R2: on the backup screen, choose Share a gallery, tick the collections to show (Choose pictures picks single ones in a collection) and press Publish. Visitors see only what you chose, by a link or with a password, and your backup is never touched.',
      button: 'Share a gallery',
      going: { gallery: true },
    },
    {
      id: 'howWindowClosed',
      said: whenClosed(closing),
      button: 'Settings for closing',
      going: { row: 'keepRunning' },
    },
    {
      id: 'howLeaveOut',
      said: `On ${findStep}, choose Look inside or Where the space goes on a source, then Leave out beside the folder. Nothing in the folder is touched.`,
      button: findStep,
      going: { step: 'find' },
    },
    {
      id: 'howCloudInside',
      said: `On ${findStep}, choose Look inside or Where the space goes on cloud storage added as a source. Keevoro says how many requests listing it takes, which the storage may charge for, and lists it only if you choose; nothing is downloaded, and the list is remembered.`,
      button: findStep,
      going: { step: 'find' },
    },
    {
      id: 'howKinds',
      said: 'Choose photos, videos or other files in Settings, This backup, What it backs up. A source can have its own choice under File types beside it.',
      button: 'What it backs up',
      going: { row: 'wants' },
    },
    {
      id: 'howNewComputer',
      said: 'Install Keevoro on the new computer and choose Manage backups, then “Open a backup that is already somewhere”. Point it at the drive or cloud storage your backup is in: it reads the notes it keeps there and carries on without sending anything again. Then say where your photos are on the new computer. Your backup is ordinary files and folders, so you can also copy it anywhere without Keevoro.',
      button: 'Open a backup that is already somewhere',
      going: { opening: true },
    },
  ]

  return (
    <>
      <Intro>Short answers, each with a way straight there.</Intro>
      <Group>
        {answers.map((a) => (
          <Row
            key={a.id}
            id={a.id}
            about={a.said}
            control={a.button && a.going && <RowButton onClick={() => a.going && props.onGo(a.going)}>{a.button}</RowButton>}
          />
        ))}
      </Group>
    </>
  )
}

export function CompareSection(props: {
  api: Backend
  /** What is being kept, in bytes: the size the comparison is set to. */
  keptBytes: number
  /** Opens Keevoro's own form for a kind of storage; none before a backup is started. */
  onSetUp?: (setUp: SetUp) => void
  onProblem: (error: unknown) => void
}) {
  const [open, setOpen] = useState(false)
  const size = props.keptBytes > 0 ? `about ${sizeSaid(gigabytesToAsk(props.keptBytes))}` : null
  return (
    <>
      <Intro>
        Not sure where to buy cloud storage? Stratus, made by Adam Sparshott, compares what it costs. Keevoro shows its
        prices, cheapest first, for {size ? 'the size of this backup' : 'the size you choose'}.
      </Intro>
      <Group
        footnote={`Keevoro fetches the prices from Stratus each time, and tells it only three things: the size${size ? ` (${size})` : ''}, your currency, and which kinds of storage to show. The prices are Stratus’, not Keevoro’s.`}
      >
        <Row
          id="compare"
          title="Stratus"
          about={size ? `What cloud storage for ${size} costs, provider by provider.` : 'What cloud storage costs, provider by provider.'}
          control={<RowButton onClick={() => setOpen(true)}>Compare providers</RowButton>}
        />
      </Group>
      {open && (
        <CompareSheet
          api={props.api}
          keptBytes={props.keptBytes}
          onClose={() => setOpen(false)}
          onSetUp={
            props.onSetUp &&
            ((setUp) => {
              setOpen(false)
              props.onSetUp?.(setUp)
            })
          }
          onProblem={props.onProblem}
        />
      )}
    </>
  )
}
