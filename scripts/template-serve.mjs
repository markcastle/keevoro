// Shows a gallery template in your browser with a made-up gallery, under
// the same headers a published gallery is served with:
//
//   npm run template:serve
//   npm run template:serve -- path/to/your/template
//
// Then open the address it prints. Add `--no-downloads` to see the
// gallery as it is when originals may not be downloaded, `--empty` for a
// gallery with nothing in it, and `--port 8080` to choose the port.
// Anything the content security policy blocks is said in the browser's
// console (in its developer tools).

import { makeGallery, serveTemplate } from './template-sample.mjs'

const args = process.argv.slice(2)
const flag = (name) => args.includes(name)
const portAt = args.indexOf('--port')
const port = portAt >= 0 ? Number(args[portAt + 1]) : 8317
const folder = args.find((a, n) => !a.startsWith('--') && args[n - 1] !== '--port') ?? 'plugins/templates/plain'

const sample = makeGallery({ downloads: !flag('--no-downloads'), empty: flag('--empty') })
const served = await serveTemplate(folder, sample, { port })
console.log(`Showing ${folder} at ${served.address}/ with a made-up gallery of ${sample.gallery.items} pictures.`)
console.log('Press Ctrl+C to stop.')
