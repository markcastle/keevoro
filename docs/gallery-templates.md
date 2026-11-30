# Making a gallery template

A Keevoro gallery is a small website that shows pictures someone chose from their backup, to the people they share its address with. How it looks is a **template**: a folder of HTML, CSS, JavaScript and pictures. Keevoro comes with one, called Plain. This guide is for anyone who would like to make another.

You need to know some HTML, CSS and JavaScript. You do not need Rust, a build tool or anything from Keevoro's servers.

Nothing here is in the app yet. Templates are step 3 of the plugin work in [plugins.md](plugins.md): the format, the rules and the checks are in, so templates can be made and tested now. The gallery publisher that serves them (step 4, [gallery-cloudflare.md](gallery-cloudflare.md)) is built too, and the app will offer them once its screens (step 5) are.

## What a template is

- **A folder Keevoro reads, never runs.** It is a *pack*: a plugin that holds only data. Its script runs in the browser of the person looking at the gallery, not on the computer of the person who made it, so it can never touch anyone's files.
- **One look, many galleries.** The same template shows every gallery made with it. What changes from one gallery to the next is the data it is given: the title, the pictures, and the owner's choices for your settings.
- **The owner chooses, you suggest.** Settings such as an accent colour are yours to offer, in your `plugin.toml`. Keevoro draws the form for them, in its own words and style, and hands your template what was chosen.
- **It only ever talks to its own gallery.** Every page is served with a strict content security policy: your template can load files from the gallery's own address and nowhere else. No web fonts from elsewhere, no analytics, no scripts from a CDN. Visitors' details stay with the gallery.

## A template in five minutes

Plain is yours to build on. Unlike the rest of Keevoro, it is under the [MIT licence](../plugins/templates/plain/LICENSE.md): copy Plain, change it as much as you like, and publish, share or sell your own template made from it. The one thing the licence asks is that you keep its notice, `LICENSE.md`, in your copy. Your own template can then be under any licence you choose, given in its `plugin.toml`.

1. Copy Plain, which is in [plugins/templates/plain](../plugins/templates/plain), to a folder of your own, say `my-look`.
2. Change `id`, `name`, `purpose` and `author` in `my-look/plugin.toml` (more below). Use a reverse domain name you own for the id, such as `com.example.template.my-look`.
3. See it with a made-up gallery of 328 pictures, under the same headers a real gallery is served with. From a copy of Keevoro's repository, after `npm install`:

   ```sh
   npm run template:serve -- my-look
   ```

   Open the address it prints. Edit your files and reload the page. Add `--no-downloads` to see a gallery whose owner did not allow downloads, or `--empty` for one with nothing in it yet. Anything the policy blocks is said in your browser's console, in its developer tools.
4. List your files and check them against the rules:

   ```sh
   keevoro plugin pack my-look
   keevoro plugin check my-look
   ```

   `check` says, file by file and line by line, anything the gallery's policy would block. Pack again after every change.
5. Run the browser test that Plain passes, on your template:

   ```sh
   npm run template:test -- my-look
   ```

   It opens your template in a real browser, as a computer, a phone and in dark mode, and saves screenshots to `ui/tests/template-screens/`. It is written for Plain, so a very different design may need its own version of the test, but the checks at the top (nothing blocked, nothing fetched from elsewhere, no errors) apply to every template.
6. When you are happy, make a signing key once with `keevoro plugin keygen` and sign it with `keevoro plugin sign my-look --key FILE`. See [Writing plugins](command-line.md#writing-plugins).

## The files

```
my-look/
  plugin.toml      what it is, and its settings
  index.html       the page visitors open first
  preview.png      the picture shown when choosing a look (or preview.webp)
  my-look.css      anything else you need, in folders if you like
  my-look.js
  files.toml       written by `keevoro plugin pack`
  signature.toml   written by `keevoro plugin sign`
```

### plugin.toml

```toml
id = "com.example.template.my-look"
name = "My look"
purpose = "A gallery with large pictures and room to breathe."
version = "1.0.0"
interface = "template@1"
kind = "pack"
author = "Example Ltd"
licence = "MIT"

[settings]
accent = { label = "Accent colour", kind = "choice", choices = ["Blue", "Green", "Orange"], default = "Blue" }
columns = { label = "Pictures across", kind = "choice", choices = ["Fewer", "Standard", "More"], default = "Standard" }
appearance = { label = "Light or dark", kind = "choice", choices = ["Automatic", "Light", "Dark"], default = "Automatic" }
names = { label = "Show file names", kind = "switch", default = false }
```

- `interface` is always `template@1` and `kind` is always `pack`. A pack has no `entry` and needs nothing from Keevoro: no `[needs]`.
- `purpose` is one sentence, ending in a full stop, that a person reads when choosing a look.
- **Settings** are `text` (a line the owner types), `choice` (one of a list you give) or `switch` (on or off). Keep them few. Use `choice` rather than `text` wherever you can: a list of named colours is kinder to the owner than a box asking for a colour code, and it can never break your CSS.
- **The title is always given.** Every gallery has one, so you cannot declare a setting called `title`.
- The rest of the rules for `plugin.toml` are in [developing.md](developing.md#plugins).

### What a template may hold

Only files a web page is made of, and nothing that runs on a computer:

| Kind | Endings |
| --- | --- |
| Pages, styles and script | `.html`, `.css`, `.js` |
| Data | `.json` |
| Pictures | `.svg`, `.png`, `.jpg` or `.jpeg`, `.webp`, `.avif`, `.gif`, `.ico` |
| Fonts | `.woff2` |
| Notes | `.txt`, `.md` |

Plus `plugin.toml` and the two files Keevoro writes beside it. Anything else is refused by name, such as `"setup.exe" can't be part of a template`. Pictures and fonts must really be what their ending says (Keevoro looks at how the file starts), and text files must be UTF-8. A template may hold at most 2,000 files and 20 MB, and no one file over 8 MB. Folders inside are fine.

### preview.png

The picture Keevoro shows when someone is choosing how their gallery looks: your template, with pictures in it, at about 960 by 600 pixels. `preview.webp` works too. `npm run template:test` can make one for you from the made-up gallery: set `KEEVORO_TEMPLATE_PREVIEW=my-look/preview.png` when you run it.

## What your template is given

When someone visits a gallery, the publisher has put three kinds of thing beside your files, at the gallery's own address:

1. **`gallery.json`**, next to your `index.html`: the title, the settings, whether originals may be downloaded, and where everything else is.
2. **The list**, in parts: the pictures to show, a few hundred at a time.
3. **The pictures themselves**: small ones for a grid, large ones for looking at, stills and playable copies of videos, and, only if the owner allowed it, the originals.

Fetch `gallery.json` with a relative address (`fetch('gallery.json')`) and everything else from the paths it gives. Never build an address yourself, and never assume where something lives: the publisher may lay a gallery out differently from one service to the next.

### Why a list of its own, not the backup's index

A backup already has an index, written by `crates/keevoro-index` as "the list of what is here, for a gallery to read". Templates do not read it. It describes the *whole* backup, and a gallery shows only what its owner chose. If a template read the index, anyone with the gallery's address could see the names, folders and number of every picture that was left out, and that must never happen. So the publisher makes a list for the gallery from the index, holding the chosen pictures and nothing else: no other names, no counts that include anything left out, no folders but the names of the collections themselves. It is also smaller and comes in parts, so a gallery of 30,000 pictures shows its first screen after one small download.

Like the index, neither file ever carries where a picture was taken or a camera's serial number. Where a picture was taken is only ever in the original, which is why the owner is warned before allowing downloads.

### gallery.json

```json
{
  "contract": "template@1",
  "title": "Family photos",
  "settings": { "accent": "Blue", "columns": "Standard", "names": false },
  "downloadOriginals": true,
  "paths": {
    "list": "list/{part}.json",
    "thumb": "previews/thumb/{id}.webp",
    "display": "previews/display/{id}.webp",
    "poster": "previews/poster/{id}.webp",
    "video": "previews/video/{id}.mp4",
    "original": "originals/{id}/{name}"
  },
  "parts": 1,
  "items": 3,
  "published": "2026-11-29T10:00:00Z"
}
```

| Field | What it is |
| --- | --- |
| `contract` | Always `template@1`. Check it, and show your failure state for anything else. |
| `title` | The gallery's title, as the owner wrote it. Show it as written. |
| `settings` | Every setting in your `plugin.toml`, with the owner's choice or your default. Text and choices are text, exactly as written in your `choices`; switches are `true` or `false`. Treat anything unexpected as your default. |
| `downloadOriginals` | Whether visitors may download originals. Show a download button only when it is `true`. |
| `paths` | Where each thing is, relative to `gallery.json`. Put a part's number in place of `{part}`, an item's `id` in place of `{id}`, and its `name`, percent-encoded with `encodeURIComponent`, in place of `{name}`. `original` is there only when downloads are allowed. |
| `parts` | How many parts the list has. Always at least 1. |
| `items` | How many pictures and videos the gallery shows in all. |
| `published` | When the owner last pressed Publish, in UTC. |

### The list

Part 0 is `list/0.json` with the paths above. It lists every collection, then the first few hundred items. Later parts hold only items.

```json
{
  "contract": "template@1",
  "part": 0,
  "collections": [
    {
      "id": "holidays-spain-2009",
      "title": "Spain 2009",
      "within": ["Holidays"],
      "photos": 2,
      "videos": 1,
      "from": "2009-07-12",
      "to": "2009-07-19",
      "cover": "9f2c4be1a07d33e8",
      "part": 0
    }
  ],
  "items": [
    {
      "id": "9f2c4be1a07d33e8",
      "collection": "holidays-spain-2009",
      "kind": "photo",
      "name": "IMG_0048.jpg",
      "w": 4032,
      "h": 3024,
      "taken": "2009-07-12T21:03:11",
      "dateSource": "exif",
      "blurhash": "LKO2?U%2Tw=w]~RBVZRi};RPxuwH",
      "previews": ["thumb", "display"]
    },
    {
      "id": "41aa09cd7e5b2f10",
      "collection": "holidays-spain-2009",
      "kind": "video",
      "name": "MVI_0050.MOV",
      "w": 1920,
      "h": 1080,
      "taken": "2009-07-19T21:10:02",
      "dateSource": "video",
      "duration": 37.4,
      "previews": ["poster", "video"]
    }
  ]
}
```

A **collection** is one of the owner's folders, or a set of pictures Keevoro grouped for them.

| Field | What it is |
| --- | --- |
| `id` | Items name their collection by it. |
| `title` | Its own name, such as `Spain 2009`. |
| `within` | The names of the collections it sits inside, outermost first. Empty at the top. |
| `photos`, `videos` | How many the gallery shows from it. |
| `from`, `to` | The first and last day of what is shown, when known. |
| `cover` | The `id` of an item to stand for it, such as on a contents list. |
| `part` | The part its first item is in. |

An **item** is a photo or a video. Items come in the order to show them, each collection in one run, and a run can carry on into the next part.

| Field | What it is |
| --- | --- |
| `id` | 16 hexadecimal characters. The same picture can be in two collections, with the same `id`. |
| `collection` | The `id` of its collection. |
| `kind` | `photo` or `video`. |
| `name` | The file's name, such as `IMG_0048.jpg`. Use it for alt text, a caption and a download. Never a folder. |
| `w`, `h` | Its size in pixels, upright, when known. The previews keep its shape. Not always there: lay out your grid so it works without them. |
| `taken` | When it was taken, as precisely as is known: `2009`, `2009-07`, `2009-07-12` or `2009-07-12T21:03:11`. It is the camera's own clock, with no time zone, so show it as it is (format it as UTC in JavaScript, or it can move a day). Not there when Keevoro does not know: a file's modified time is never given as when a picture was taken. |
| `dateSource` | Where `taken` came from: `exif` (the camera), `video`, `filename` or `folder` (often only a year or a month). |
| `duration` | Seconds, for a video whose length is known. |
| `blurhash` | A tiny blurred stand-in you can draw while a picture loads, if you want to. |
| `previews` | Which pictures exist for it. A photo has `thumb` (400 pixels on its long edge) and usually `display` (2,048). A video has `poster`, a still at 2,048, and `video` when it can be played in a browser (MP4, H.264 and AAC). A video with no `video` is shown as a still. |

Do not assume how many items a part holds; Keevoro writes 500 today. Fetch part 0 first, show it, and fetch the next part as the visitor nears the end of what you have shown.

Items with nothing to show yet (a photo with no `thumb`, a video with no `poster`) are left out by the publisher, which tells the owner.

The JSON Schemas for both files, checked by Keevoro's tests against the code that writes them, are [keevoro.gallery.v1.schema.json](../crates/keevoro-index/schema/keevoro.gallery.v1.schema.json) and [keevoro.gallery-list.v1.schema.json](../crates/keevoro-index/schema/keevoro.gallery-list.v1.schema.json), with the examples above in [schema/examples](../crates/keevoro-index/schema/examples).

## The rules a template must keep

Every answer from a gallery carries these headers. They are defined once, as `GALLERY_HEADERS` in `crates/keevoro-plugin/src/template.rs`, where the publisher reads them, and the browser test serves your template with exactly the same:

```
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; media-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
Permissions-Policy: camera=(), microphone=(), geolocation=()
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
```

In practice:

- **Everything comes from the gallery's own address.** Scripts, styles, fonts, pictures, video and `fetch` all use relative addresses to your own files or to the paths in `gallery.json`. Nothing from another site, not even a font.
- **Script lives in `.js` files.** No `<script>` with code written inside it, no `onclick="..."` or any other `on...=` attribute. Load your script with `<script src="my-look.js" defer></script>` and add listeners from it.
- **Style lives in `.css` files.** No `<style>` in the page and no `style="..."` attributes. Setting `element.style.something` or a custom property from your script is fine.
- **No code made from text.** No `eval`, `new Function`, or `setTimeout` given a string.
- **No pages inside pages, and nothing that moves addresses.** No `<iframe>`, `<object>`, `<embed>` or `<base>`, and no `<meta http-equiv="refresh">`.
- **No forms that send anything.** A gallery has nothing to send. A link to another site is allowed, but `check` mentions it, because a visitor who follows it leaves the gallery.
- **Nothing remembered about visitors.** No cookies, `localStorage`, `sessionStorage` or `indexedDB`, and no tracking of any kind. What a visitor did is forgotten when they close the page.
- **Names are text, never markup.** Titles and file names come from the owner's folders and can hold anything, including `<`. Set them with `textContent`, never `innerHTML`.

### What `keevoro plugin check` looks for

It reads every `.html`, `.svg`, `.css` and `.js` file and says, with the file and line:

| It refuses | It mentions, as worth a look |
| --- | --- |
| A `src`, `href`, `srcset`, `poster`, `data` or similar that leads to another site (`https://`, `http://` or `//host`), a `javascript:` address, or a `data:` address | A link (`<a href>`) to another site, or a `mailto:` |
| CSS `url(...)` or `@import` from another site, or a `data:` address, and `expression()` | Any other web address in CSS, or in JavaScript, even in a comment |
| `<script>` with code inside it, `<style>`, `style="..."` and every `on...=` attribute | `innerHTML`, `outerHTML`, `insertAdjacentHTML` and `document.write` |
| `<base>`, `<iframe>`, `<frame>`, `<object>`, `<embed>` and `<meta http-equiv="refresh">` | `localStorage`, `sessionStorage`, `document.cookie`, `indexedDB` and `sendBeacon` |
| A form that sends to another site, `eval(`, `new Function(` and `setTimeout` or `setInterval` given a string | Any other form, an `<img>` with no `alt`, and a script or style sheet the page loads that is not in the template |
| Script inside an SVG, no `index.html`, no `preview.png` or `.webp`, and a setting called `title` | |

**Be clear about what this is.** The check is a help for honest authors: it reads text, and someone determined to can write code it does not recognise. What actually protects visitors is the content security policy, which the publisher sets on every answer and the visitor's browser enforces whatever your files say. A template that slips something past the check is still stopped by the browser.

## What every template should do

Plain does all of these, and the browser test checks most of them.

- [ ] **Works with the keyboard alone.** Every picture can be reached with Tab and opened with Enter. In a viewer, the left and right arrow keys move, Escape closes, and focus goes back to the picture the visitor was looking at.
- [ ] **Works without a mouse.** On a phone or tablet, a tap opens a picture and a swipe moves to the next.
- [ ] **Says what each picture is.** Alt text from the file name, and a label that says photo or video and when it was taken.
- [ ] **Fits a phone.** Nothing reaches past the side of a 360-pixel-wide screen, and text is readable without zooming.
- [ ] **Light and dark.** Follows the visitor's own setting (`prefers-color-scheme`), unless you offer a setting for it.
- [ ] **Keeps still when asked.** Honours `prefers-reduced-motion`: no sliding, zooming or fading for visitors who turned motion down.
- [ ] **Readable.** Text meets a contrast of at least 4.5 to 1 in both light and dark, including on your accent colours.
- [ ] **Quick.** Fetches part 0 of the list and nothing more until it is needed, loads pictures lazily, and keeps the page from jumping as they arrive.
- [ ] **Kind when things go wrong.** Says plainly when the gallery is empty, and when it couldn't be opened, with a way to try again.
- [ ] **Shows downloads only when allowed.** No download button unless `downloadOriginals` is `true`.
- [ ] **Text can be selected and copied.**

## How Plain does it

Plain is worth reading before you start. It is about 500 lines of JavaScript with no dependencies.

- A grid of square tiles, as phones show pictures, so it needs no sizes to lay out and never jumps. Each collection has its name, the collection it sits in, its dates and its count; a collection of 60 or more spanning several months is split by month.
- The viewer is a `<dialog>`, which gives keyboard focus, Escape and a page behind it that cannot be reached, for free. It shows the small picture at once and the large one when it arrives, with its shape known from `w` and `h` so nothing moves.
- Settings arrive as words (`"Green"`), which Plain turns into `data-` attributes on the page, so its CSS does the rest. Anything it does not recognise falls back to its default.
- Dates are formatted as UTC, in British English, so `2009-07-12` is always "12 July 2009".

## When the contract changes

Anything a `template@1` template relies on stays as it is. New, optional fields may be added to `gallery.json` and the list, so ignore fields you do not know. A change that would break a template becomes `template@2`, and Keevoro will say which interface each template was made for.
