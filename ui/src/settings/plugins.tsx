// Settings, Plugins: what Keevoro has been given to do more, each plugin
// with what it is for, its version, its marks ("Built in", "Sandboxed"),
// the internet addresses it may reach and the keys it uses, each saved or
// not, with Forget. A key is never shown, only whether it is saved.
//
// Only the plugins built into Keevoro are here for now; installing others
// comes later, with its own consent screen (docs/plugins.md).

import { useEffect, useState } from 'react'
import type { Backend, PluginKey, PluginView } from '../backend'
import { Group, Intro, Row, RowButton, Said } from './parts'

/** The one plugin whose key can be forgotten from here today. */
const CLOUDFLARE_GALLERY = 'com.keevoro.publisher.cloudflare-gallery'

/** What a plugin may reach, in a sentence. */
function reachWords(plugin: PluginView): string {
  if (plugin.kind === 'pack') return 'Made of pages, styles and pictures alone: it runs no code in Keevoro and reaches nothing.'
  if (plugin.hosts.length === 0) return 'Reaches nothing on the internet.'
  return `May reach only ${plugin.hosts.join(', ')}, and only when you ask it to.`
}

export function PluginsSection(props: { api: Backend; onProblem: (error: unknown) => void }) {
  const { api, onProblem } = props
  const [plugins, setPlugins] = useState<PluginView[] | null>(null)
  const [said, setSaid] = useState<string | null>(null)
  useEffect(() => {
    api.plugins().then(setPlugins).catch(onProblem)
  }, [api, onProblem])

  const forget = (plugin: PluginView, key: PluginKey) =>
    api
      .saveGalleryKey({ forget: true })
      .then(() => api.plugins())
      .then((now) => {
        setPlugins(now)
        setSaid(`Forgot the ${key.label} ${plugin.name} used. You can give it again when you next need it.`)
      })
      .catch(onProblem)

  return (
    <>
      <Intro>
        Plugins add to what Keevoro can do, such as sharing a gallery. Each one runs shut away from your files, reaches
        only the addresses listed for it, and never sees your keys: Keevoro adds them to its requests itself.
      </Intro>
      {plugins?.map((plugin) => (
        <Group key={plugin.id} className="kv-plugin">
          <div className="kv-row" id={`setting-plugin-${plugin.id}`}>
            <div className="kv-row-main">
              <div className="kv-row-text">
                <span className="kv-row-head">
                  <span className="kv-row-title">{plugin.name}</span>
                  <span className="badge">{plugin.mark}</span>
                  <span className={plugin.sandboxed ? 'badge safe' : 'badge danger'}>
                    {plugin.sandboxed ? 'Sandboxed' : 'Not sandboxed'}
                  </span>
                </span>
                <span className="kv-row-about">{plugin.purpose}</span>
                <span className="kv-row-about">{reachWords(plugin)}</span>
                {plugin.problem && <span className="kv-row-about refused">{plugin.problem}</span>}
              </div>
              <div className="kv-row-end">
                <span className="kv-row-value">Version {plugin.version}</span>
              </div>
            </div>
          </div>
          {plugin.keys.map((key) => (
            <Row
              key={key.name}
              id={`plugin-${plugin.id}-${key.name}`}
              title={key.label}
              about={key.saved ? 'Saved in your computer’s keychain, and never shown again.' : 'Not saved. It is asked for when it is needed.'}
              control={
                key.saved && plugin.id === CLOUDFLARE_GALLERY && key.name === 'token' ? (
                  <RowButton onClick={() => void forget(plugin, key)}>Forget</RowButton>
                ) : undefined
              }
            />
          ))}
        </Group>
      ))}
      {plugins && <p className="quiet small kv-plugins-later">More plugins will be offered here later.</p>}
      <Said>{said}</Said>
    </>
  )
}
