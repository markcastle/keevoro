# Plugins for Keevoro

A design to react to, not a finished specification. It builds on the side-chat notes and on what is already in the code, and it ends with the gallery plugin you asked about.

**Where this stands.** The design was agreed, and is being built in the order at its end. Step 1, the foundations, is in: the manifest, the package format, author signing, the catalogue check and the rules for which mark a plugin gets, in `crates/keevoro-plugin`, with the `keevoro plugin` commands for developers. Step 2, the sandbox, is in too: `crates/keevoro-plugin-host` runs a component with Wasmtime, gives it the publisher interface and nothing else, and stops it at its limits, though nothing in the app uses it yet. Step 3, packs, is in: Keevoro opens a pack, allows only passive files in it and reads them for a publisher; the gallery template contract (`template@1`) is written down for designers in [gallery-templates.md](gallery-templates.md), with the list a gallery reads, the content security policy it is served under and a check for templates; and the first template, Plain, is in `plugins/templates/plain`, tested in a real browser. Step 4, the Cloudflare gallery, is in: the publisher (`plugins/publishers/cloudflare-gallery`) puts one Worker in front of the backup's private bucket, with the gallery's pages and lists as the Worker's static assets, for anyone with the link or behind a shared password; the Worker it uploads is tested in Cloudflare's own runtime and drives Plain end to end; and `keevoro-api` can build a gallery from a backup's index and publish, update and take it down, though no screen calls it yet. The publisher interface grew to `publisher@1.1` for it, giving a gallery its own files and routes. Only the suggested shape is built: a second public bucket, the backup made public and named people are refused, each with a sentence saying it is coming. Everything about Cloudflare's API was checked against its documentation, not yet against a real account; what it makes in an account, the token it needs and what is still to try on a real one are in [gallery-cloudflare.md](gallery-cloudflare.md). Step 5a, the operations the screens will call, is in too: Plain and the Cloudflare gallery are built into Keevoro (trusted because they come inside it, marked "Built in", and still checked as any plugin is every time they are opened), and the app, the command line and the agent tools can list the plugins, say what a gallery of a backup in R2 could show and what it may cost, keep the Cloudflare API token, publish a gallery, ask whether it is up and take it down. Step 5b, the screens, is in too: **Share a gallery** on the backup screen (and in its More menu, and in Help, How do I…) is one page that asks what to show, how it looks, who can see it and whether originals may be downloaded, says what it may cost once before the first publish, takes the Cloudflare API token into a password box, and publishes with each step shown and a way to stop; once up it shows the address to copy, Publish changes when the choices differ, "12 new pictures are not in your gallery yet" after a backup adds to a collection that is up, and Take it down, asked once in place. A backup that does not go to R2 is told so, with a button that adds R2. Settings has a Plugins section listing the plugins with their marks, the addresses each may reach and the keys each uses, with Forget. Single pictures inside a collection can be chosen too: "Choose pictures" on a chosen collection opens its pictures on a page of their own, all ticked to start with, and a collection chosen picture by picture is said not to gain a backup's new pictures by itself. A workers.dev name of your own and installing other plugins are not built yet. The exact formats, the interface, the limits, and what steps 1 and 2 decided that this design leaves open, are in [docs/developing.md](developing.md#plugins).

## The short version

- **Yes, in Rust, and safely.** Plugins are normally WebAssembly components run by Wasmtime inside Keevoro. A plugin gets no files, no network and no keys unless Keevoro hands them over, one call at a time.
- **The person has the last word.** Anyone can write and sign a sandboxed plugin, and a Keevoro-signed catalogue says which have been reviewed. Native plugins are possible too, but only once the Keevoro team has approved them, and they stay off until the person switches them on, clearly marked "Not sandboxed".
- **Keevoro does the dangerous parts itself.** It reads the source files, makes every network call, holds every key and proves every copy. A plugin only decides *what* to ask for, never does it directly.
- **Most "plugins" should not contain code at all.** A gallery look, a provider preset or a set-aside rule can be plain data. Data cannot misbehave, so reach for code last.
- **The seam already exists.** `keevoro-storage` has the `ObjectStore` and `MultipartStore` traits, and `keevoro-publish` already knows nothing about S3, R2 or folders. A destination plugin is a third implementation of a trait that has two today.
- **The gallery is not a destination.** It is a *publisher*: it reads a backup that is already in R2 (previews and index) and puts a website in front of it. That distinction matters for privacy, and it is covered below.

## Three kinds of plugin, safest first

Not everything needs the same machinery. Sorting plugins by how much they can do keeps most of them harmless by construction.

| Kind | What it is | Can it run code? | Examples |
| --- | --- | --- | --- |
| **Pack** | A signed folder of data that Keevoro reads | No | Gallery templates, presets for S3-compatible providers, extra file endings, set-aside rules written as conditions |
| **Component** | A WebAssembly component implementing one Keevoro interface | Yes, sandboxed | A Dropbox or SFTP destination, a RAW decoder, the Cloudflare gallery publisher |
| **Native** | A separate program Keevoro starts and talks to | Yes, not sandboxed | Anything a component cannot do: drive a tape library, use a vendor's own SDK, talk to hardware |

The first two are safe by construction. The third is allowed because the person, not Keevoro, should have the last word about their own computer, but it is treated very differently. See "Native plugins" below.

## Why WebAssembly, and why it suits Rust

- **Deny by default.** A Wasm component starts with nothing: no file system, no sockets, no clock, no environment. Everything it can do is a function Keevoro chose to give it.
- **Typed contracts.** Interfaces are written in WIT (the component model's interface language). Rust on both sides gets generated bindings, so the contract is checked by the compiler, not by convention.
- **Wasmtime is a Rust crate.** It embeds directly in `keevoro-api`, with fuel (a CPU budget), memory limits and timeouts per call.
- **One build runs everywhere.** A plugin is one `.wasm` file for Windows, Mac and Linux. That fits how rarely the Mac and Linux builds are made.
- **Authors are not forced into Rust.** Rust is the best-supported language, but anything that compiles to a component works.

The cost is real: Wasmtime adds several megabytes to the installer and a new dependency to audit, and async calls across the boundary need care. It is still far cheaper than any other way of running someone else's code safely.

## The golden rule: plugins ask, Keevoro acts

This is the part that keeps the promises true without relying on a plugin's good manners.

- **Source files.** A plugin never receives a path or a file handle. A destination plugin receives a stream of bytes to store. "Never edit or delete original source files" stays true because the plugin has nothing to edit.
- **Network.** A plugin cannot open a connection. It asks Keevoro to make an HTTPS request, and Keevoro makes it only if the host is in the plugin's manifest, through the existing proxy handling in `keevoro_core::proxy`.
- **Keys.** Keys stay in the keychain. The plugin says "sign this request with the key called `token`" or "put the key in this header", and Keevoro attaches it after the request leaves the sandbox. The plugin never sees the value, so it cannot log or leak it.
- **Proof.** Keevoro, not the plugin, reads each copy back and compares fingerprints. A plugin cannot claim a file is safe; it can only store bytes and return them when asked.
- **Write-once originals.** That rule lives in `keevoro-publish`, above the trait. A plugin destination inherits it for free.

### What Keevoro hands a component

| Capability | Given as | Granted when |
| --- | --- | --- |
| HTTPS to named hosts | `http.send(request)` | The host is listed in the manifest and the person agreed at install |
| A key | `secrets.attach(name, where)` | The manifest names the key; the person typed it into Keevoro's own form |
| Bytes of a file being backed up | A read-only stream argument | Only destination and decoder interfaces, only for the current call |
| A little storage of its own | `state.get / set` (small, per plugin, per backup) | Always, capped in size |
| Logging | `log.line(text)` | Always; Keevoro scrubs anything that looks like a key |
| Time, randomness | Host functions | Always |

Nothing else exists from inside the sandbox.

## Native plugins: allowed, clearly marked, the person's choice

A native plugin is ordinary software. Once it runs, the operating system lets it do whatever the person's account can do: read any file, write any file, reach any address. Keevoro cannot stop that, so it must not pretend to. What it can do is make the choice informed and keep the damage a mistake can do as small as possible.

- **A separate program, never a DLL.** Keevoro starts the plugin as its own process and speaks the same interface to it over a pipe. A crash cannot take Keevoro down, and the plugin is never inside the process that holds keys in memory.
- **Same manners by default.** A native plugin is offered the same host functions as a component (ask Keevoro for the network call, ask Keevoro to attach the key). A well-behaved one uses them, and then its manifest is still a true description of what it does. The difference is that nothing enforces it.
- **Off until switched on, twice.** One setting, off by default: "Allow plugins that are not sandboxed". Then each native plugin is agreed to by itself, on a screen that says plainly: "Keevoro cannot limit what this plugin does. It can read, change and delete any file you can, and reach the internet. Install it only if you trust who made it."
- **Marked wherever it appears.** A "Not sandboxed" mark in the plugin list, on the place it backs up to, in About under what leaves the computer, and in reports.
- **Never updated silently.** Every update of a native plugin asks again and shows who signed it.
- **Must be approved by the Keevoro team.** A native plugin loads only if it is signed by its author *and* listed in Keevoro's signed catalogue (see below). "Signed by its author" alone is not enough for native code, because nothing else stands between it and the person's files. Review for a native plugin means reading its source, building it ourselves from that source, and listing the hash of *our* build.
- **One exception, for the people writing them.** With developer mode on, a developer can run their own native plugin from a folder on their own machine. Without that, nobody could write one. Developer mode is off by default and says what it does.
- **On Windows it should carry an ordinary code-signing certificate too,** or Windows and antivirus tools will warn about it anyway.
- **Honest about the promise.** While a native plugin is installed, Keevoro can no longer promise on its own that source files are never changed. The warning screen says so. That is the real price, and it is the person's to pay or not.
- **Developers get a proper path.** The same template, the same conformance tests and the same interface, so a plugin can start native and move into the sandbox later without being rewritten.

## Extension points, in the order I would build them

1. **Destination.** Implements the same operations as `ObjectStore` (check connection, head, get, put, list, and optionally multipart). Highest value, and the seam is proven.
2. **Publisher.** Takes a backup that already exists and publishes something from it. The gallery is the first one.
3. **Decoder.** Reads a kind of file Keevoro does not understand (a RAW format, a sidecar) and returns its date, size and a preview. `keevoro-media` already has a `Decoder` trait.
4. **After-backup step.** Told what happened and allowed to send a summary somewhere.

Sources, and anything that draws its own screens, wait. Sources touch the files we promise never to change. Custom screens mean running a stranger's web code in the app window.

**One plugin, one extension point.** A plugin that wants to be a destination and a publisher ships as two. That keeps each consent screen short and each interface small.

## The manifest

Read and shown to the person before any code runs.

```toml
id = "com.example.dropbox"        # stable, reverse-domain
name = "Dropbox"
purpose = "Backs up to a folder in your Dropbox."
version = "1.2.0"                 # the plugin's own version
interface = "destination@1"       # which Keevoro interface, and which version of it
author = "Example Ltd"
homepage = "https://example.com/keevoro-dropbox"
licence = "MIT"

[needs]
hosts = ["api.dropboxapi.com", "content.dropboxapi.com"]
keys = [{ name = "token", label = "Dropbox access token" }]

[settings]                         # drawn by Keevoro, not by the plugin
folder = { label = "Folder in Dropbox", kind = "text", default = "/Keevoro" }
```

- **Two version numbers.** The plugin's own (`version`) and the interface it was built for (`interface`). Keevoro lists the interface versions it supports and refuses the rest with one plain sentence.
- **Settings are data.** Keevoro draws the form, so the look, the wording rules, keyboard use and screen readers all stay ours.
- **No wildcards in hosts.** Exact names only. A plugin that needs a per-account host (as R2 does) declares a pattern Keevoro understands, such as `{account}.r2.cloudflarestorage.com`, filled from a setting and shown to the person.

## Installing, updating and removing

- **Signed.** Every plugin is signed. Keevoro checks the signature and the file's hash before loading it, every time.
- **Consent in plain words.** One screen at install: "Dropbox, by Example Ltd. It will send the files you back up to dropbox.com. It will ask you for a Dropbox access token." Two buttons.
- **An update never widens silently.** If a new version asks for another host or another key, Keevoro stops and asks again.
- **Roll back with one button.** The previous version stays on disk.
- **A broken plugin cannot hang a backup.** Each call has a time, memory and CPU limit. A plugin that crashes or overruns is switched off, the person is told which one, and the backup stops cleanly at that place and carries on with the others.
- **Kill switch.** A signed list of withdrawn plugins that Keevoro checks, so one found to be harmful is turned off everywhere.
- **Removal keeps your backup readable.** The catalog records which plugin and version wrote each place. Removing the plugin does not remove the record, and Keevoro says "this place needs the Dropbox plugin to be read".

### Who signs, and how

Two different signatures answer two different questions, so there are two signers.

**1. The author signs: "this really came from me, unchanged."**

- A developer makes a key pair once with `keevoro plugin keygen`. It is an Ed25519 key (small, fast, well supported in Rust). The private half never leaves their machine or their build service.
- `keevoro plugin pack` builds the package: the manifest, the files, and a list of every file's hash. `keevoro plugin sign` signs that list.
- Keevoro checks the signature and every hash before loading, every time.
- The key *is* the identity. The install screen shows the author's name and a short fingerprint of the key. An update must be signed by the same key, as phone apps work, so nobody else can ship "version 2" of someone's plugin.
- Changing keys needs a handover note signed by the old key. A lost key means a new plugin id; that is harsh but it is what makes the rule worth anything.

**2. Keevoro signs the catalogue: "we looked at this."**

- You keep a catalogue: a list of plugins, versions and hashes that have been reviewed. The catalogue file is signed with Keevoro's own key, and the public half is built into the app.
- "Reviewed" means something specific and checkable: the manifest matches what the plugin does, it passes the conformance tests, and it was built from source you can see.
- The same key signs the list of withdrawn plugins (the kill switch).
- **Where that key lives matters.** Not in the public repository and not in ordinary CI. A root key kept offline (a hardware key in a drawer) signs a working key that expires every few months; the working key signs the catalogue from a small private repository. If the working key leaks, it is replaced without shipping a new app.

**What the person sees** is one of three marks, next to the sandbox mark:

| Mark | Means | Loads by default? |
| --- | --- | --- |
| **Reviewed** | Signed by its author and listed in Keevoro's signed catalogue | Yes |
| **Signed by its author** | Signed, but nobody at Keevoro has looked at it | After a plain warning, once per author |
| **Unsigned** | No signature | Only with developer mode on |

For **sandboxed** plugins and packs the power sits with people and developers: anyone can write and sign one without asking permission, and anyone can choose to run it. There the catalogue is a recommendation, not a gate, because the sandbox does the protecting.

For **native** plugins the catalogue *is* the gate. Only "Reviewed" native plugins load (outside developer mode), and the person still has to switch them on and agree to the warning. Team approval and the person's consent are both needed; neither replaces the other.

**Later, if it earns its keep:** build provenance (Sigstore), which proves a plugin was built by a named public repository's own build, not on someone's laptop. It is a stronger claim than a key, but it needs more moving parts, so the package format should leave room for it without requiring it.

## Stored data and the updating rule

The outside tester's rule applies in full: nothing a person set or backed up may be lost by an update, and that now includes plugin updates.

- A place written by plugin version 1 must be readable by version 2. The conformance suite includes an upgrade test with a fixture written by the older version.
- `crates/keevoro-api/tests/updating.rs` gains cases for: a catalog that mentions a plugin that is no longer installed, a plugin updated between two looks, and a plugin rolled back.
- Plugin state lives beside the catalog, never inside the plugin's own folder, so removing and reinstalling loses nothing.

## Keeping the three front doors the same

Plugins fill existing operations; they do not add new ones to the register at first. A Dropbox place is chosen with the same `destination` operations from the app, the command line and the agent tools. Three small new operations manage plugins themselves (list, install, remove), and for agents, installing is refused unless a person allowed changes, like every other change.

## What leaves the computer

The About page lists this today as fixed text. With plugins it becomes a live list built from the installed manifests: each plugin, the hosts it may reach, and whether it is switched on. The report form also names any plugin involved in a failure, so a plugin's fault is not filed as Keevoro's.

## The gallery

This is the first plugin you want, and it shapes the design more than Dropbox does.

### What it is

A backup to R2 already has three folders: `originals`, the previews, and `index` ("the list of what is here, for a gallery to read"). So the gallery does not need to be a destination. It is a **publisher**: it takes a backup that is already in R2 and puts a website in front of the previews and the index.

It comes as two things:

- **The Cloudflare publisher** (a component). It creates the site, uploads the template's files, and connects the site to the bucket.
- **Templates** (packs). Each is a folder of HTML, CSS and a little script that reads the index and shows the pictures. Different looks are different packs, with no new code in Keevoro for each one.

### The privacy trap to avoid

Making the backup bucket itself a public CDN would publish **every original**, including anything the person never meant to share, at full size with location data in it. A backup tool must not do that by accident.

All three shapes are offered. The person chooses; Keevoro's job is to say truthfully what each one means.

| Shape | What a stranger can reach | Does choosing pictures really limit it? | Needs your own domain? |
| --- | --- | --- | --- |
| **A Worker in front of a private bucket** (suggested) | Only what the Worker agrees to hand over | Yes. The Worker checks every request against what was chosen | No |
| **A second, public bucket of chosen previews** | Everything in that second bucket | Yes. Only chosen pictures are ever copied there | Yes, for real use |
| **The backup bucket itself made public** | Every file in the backup, originals included, to anyone who has or guesses its address | No. See below | Yes, for real use |

**Why choosing does not limit a public bucket.** R2 makes a whole bucket public or not; it has no per-file switch. With the backup bucket public, deselecting a picture only leaves it out of the gallery's pages. The file is still served to anyone who asks for its address. A stranger cannot list the bucket, so they would need to know or guess the name, but file names such as `IMG_0048.jpg` are easy to guess from their neighbours. So for this shape the choice of pictures is honest only as "what the gallery shows", never as "what is private".

That is the warning, in the person's words, before they switch it on: "Everything in this backup, including full-size originals you have not chosen, can be fetched by anyone who has or guesses its address. Choosing pictures only changes what the gallery shows." Then it is their decision, and Keevoro does it.

In every shape, people choose what is shown by collection, folder or single picture, publishing nothing is the starting point, and the summary says it in numbers: "3 collections, 412 pictures, visible to anyone with the link."

### How the pictures get an address without your own domain

You have only ever served R2 through a custom domain, and for a *public bucket* that is indeed the only proper way. (R2 also offers an `r2.dev` address, but Cloudflare limits its speed and says it is for trying things out, not for real use.) Signed S3 addresses would work but are wrong for a gallery: they expire, they are long, and they cannot be cached well.

The Worker shape avoids the question. A Worker can be given the bucket directly (a "binding") and read files from it inside Cloudflare, with no S3 calls, no signed addresses and no public bucket. And every Worker gets a free address of its own, such as `family-photos.yourname.workers.dev`. So:

- the gallery's pages, the index and every picture are all served from that one address;
- a person with no domain gets a working gallery straight away;
- a person with a domain can attach it later, as you do today, with nothing else changing.

This is the main reason I suggest the Worker first: it is the only shape that works for someone without a domain, and the only one where choosing pictures truly limits what is public.

### What a gallery costs the person

Checked against Cloudflare's pricing pages on 29 November 2026. Prices change, so the publisher should link to Cloudflare's own page and not repeat figures as promises.

**Sending pictures to visitors is free in every shape.** R2 never charges for data leaving it ("egress"), whether a picture is read through your own domain, through a Worker or through the S3 API. A custom domain is not what makes it free.

What *can* cost money:

| What | Free each month | After that | Who it affects |
| --- | --- | --- | --- |
| Storing the pictures | 10 GB | $0.015 per GB | Already paid for as the backup; the gallery adds nothing in the Worker and public-bucket shapes, and a second copy of the previews in the second-bucket shape |
| Reading a picture from R2 (a "Class B operation") | 10 million reads | $0.36 per million | Every shape, each time a picture is fetched and was not already cached |
| Running the Worker | 100,000 requests a day on the free Workers plan | Nothing: on the free plan the gallery pauses until midnight UTC, it is never billed | Worker shape only |
| Running the Worker on the paid plan | 10 million requests | $5 a month for the plan, then per million | Only people who already chose the paid Workers plan |

What this means in practice:

- **A family gallery costs nothing extra.** Ten million reads a month is far beyond what one is likely to see.
- **The Worker shape on the free Workers plan cannot run up a bill.** At most 100,000 requests a day reach it, about 3 million a month, which is under R2's 10 million free reads. If a link went viral, or someone hammered it on purpose, the gallery would pause for the rest of the day; nobody would be charged.
- **A public bucket has no such ceiling.** It is fast and cached, but a determined stranger can force uncached reads. The cost is small (a hundred million reads is about $36), but it is not zero and not capped.
- **Caching keeps all of this low.** Previews never change once made, so they are served with a "keep this for a year" instruction. A visitor's browser then asks once per picture, not once per visit.

So the truthful promise Keevoro can make is: "Cloudflare does not charge for sending your pictures to visitors. With the suggested setup on Cloudflare's free plan, a gallery cannot run up a bill; if it gets very busy it pauses until tomorrow." The publish screen should say which shape and plan the person is on, and what that means for them.

**Decided: warn, then let them choose.** Before the first publish, and whenever a change could raise the cost, Keevoro says it once in plain words and leaves the decision to the person:

- What Cloudflare may charge for: storage beyond the free 10 GB, and reads beyond the free 10 million a month.
- What this gallery adds: nothing to storage in the Worker and public-bucket shapes; "about 1.2 GB more" for a second bucket of previews, worked out from the pictures chosen.
- Where they stand now, if Keevoro can tell: "This backup already uses 38 GB, so you are already past Cloudflare's free storage."
- A link to Cloudflare's own pricing page, and two buttons: Publish, and Not now.

No figures are promised, nothing is hidden behind a "more" link, and it is not repeated every time. The same warning belongs on the R2 destination itself, since the backup is where most of the storage cost comes from.

Still to check before building: Cloudflare's newer per-Worker cache works on `workers.dev` addresses (the older Cache API does not), but whether a cached answer still counts against the 100,000 daily requests needs a real test.

### Decided for the gallery

**Who can see it: all three, chosen per gallery.**

| Choice | How it works | Which shapes can do it |
| --- | --- | --- |
| Anyone with the link | A long, unguessable address | All three |
| A shared password | The Worker asks for it once and remembers the visitor | Worker only |
| Named people | Cloudflare Access: each person proves their email address | Worker only, and best with your own domain |

A public bucket cannot ask for a password or check who is visiting, because nothing stands in front of it. So choosing a password or named people means the Worker shape, and the publish screen says so instead of offering a choice that would not hold. I would build them in this order: link, password, named people. Named people needs a real test of how Cloudflare Access behaves on a `workers.dev` address and what its free allowance covers.

For the password: Keevoro stores only a scrambled form of it with the gallery, never the password itself, and the Worker limits wrong guesses.

**Originals: the gallery's owner decides when publishing.** One switch per gallery, "Visitors can download the original", off unless turned on. In the Worker shape an original is handed over only for pictures that were chosen and only when the switch is on. The switch's own words say what an original carries (next point).

**Location and camera details: removed unless asked for.** This is already true in the code today, which is good news:

- Previews are made with no location or camera data at all, and a test proves it (`published_copies_carry_no_location_or_camera_data`).
- The index never carries positions or camera serial numbers, by a written rule in `keevoro-index`.
- Location lives only in the originals. So the one place it can leak is the download switch above, whose wording must say: "Originals include where and when each picture was taken, if the camera recorded it."

Showing a map or place names in a gallery would be a later, separate choice, and it would need the index to carry location, which it deliberately does not today.

**Updating: a Publish button.** The gallery changes only when the person presses Publish. After a backup that added pictures to a published collection, Keevoro says so quietly ("12 new pictures are not in your gallery yet") with the button beside it. Updating by itself can come later as a choice.

**Taking it down: one button.** It removes the site and, for the second-bucket shape, the public copies; for the public-bucket shape it makes the bucket private again. It never touches the backup, and it says what it did and what it left alone.

### What the publisher needs from Cloudflare

A Cloudflare API token that can edit Workers scripts and read R2 (exactly which permissions, and why, are in [gallery-cloudflare.md](gallery-cloudflare.md#the-api-token)). It is held like every other key: typed into Keevoro's own form, kept in the keychain, attached by Keevoro, never seen by the plugin. The manifest lists `api.cloudflare.com` and nothing else.

### Templates

- A template is a pack: its files, a preview picture, and a short list of options (title, colours, columns) that Keevoro draws as a form.
- The template's script runs in the *visitor's* browser, not in Keevoro, so it cannot touch the person's computer. The risk it carries is to visitors, so the publisher sets a strict content security policy on the site: the template may load from the gallery's own address and nowhere else. A template cannot quietly send visitors' details to a third party.
- The contract between Keevoro and a template is written down as `template@1` in [gallery-templates.md](gallery-templates.md). A template does not read the backup's index: it reads a list made from it holding only the chosen pictures, so a gallery cannot give away the names or the number of pictures that were left out.

## What to build first

1. **Publish the destination contract.** Move the trait and its shared test suite into a small crate (`keevoro-plugin-api`) that a plugin can depend on without pulling in the engine.
2. **Prove it in-process.** Put `keevoro-storage-s3` behind that contract with no behaviour change. If our own code is uncomfortable there, an outsider's will be worse.
3. **Add the sandbox.** Wasmtime, the WIT interface, the host functions for HTTPS and keys, limits and the crash handling. Run the S3 code as a component and pass the same suite.
4. **Add the manifest, author signing, the catalogue and the install screen.**
5. **Packs.** The simplest loader of all, and the gallery templates need it.
6. **The publisher interface and the Cloudflare gallery,** with one template.
7. **Developer kit.** A template project, the test suite as a crate, a stand-in host, the `keevoro plugin` commands, and human-centred docs. Without these nobody writes a second plugin.
8. **Native plugins.** Last, because they reuse everything above and add only the separate-process runner and the warnings.

Steps 1 and 2 are worth doing even if plugins never ship: they make the storage code cleaner.

## Decided

- **Signing:** author keys plus a Keevoro-signed catalogue, with the catalogue's root key kept offline.
- **Native plugins:** approved by the Keevoro team, then switched on by the person, marked "Not sandboxed". Developer mode may run your own, on your own machine.
- **The team:** the owner alone for now. The catalogue is built so a second approver can be required later.
- **Gallery shapes:** all three offered, the Worker suggested first, with the plain warning on the public bucket.
- **Money and licences:** plugins may be paid for and may carry any licence their developer chooses; Keevoro chooses whether to approve them. The interface crate is licensed **MIT or Apache-2.0, at the developer's choice**. That is the usual pairing for Rust libraries: MIT is the simple one you suggested, and Apache-2.0 adds a patent promise some companies insist on. Keevoro itself stays under its current licence; only the small interface crate is opened up, so anyone can build against it.
- **A website for developers** comes later: submitting a plugin, seeing where its review stands, and a public list of approved ones. Until then the catalogue is a signed file and review happens by hand.
- **Installer size:** accepted. The other options were worse: a smaller interpreter (wasmi) is several times slower and does not yet handle components well; downloading the engine the first time a plugin is installed keeps the installer small but adds a second thing that can fail and must be updated; and running plugins as separate native programs gives up the sandbox. If the size hurts, the download-on-first-plugin route stays open.
- **The gallery is built as the first real plugin,** not built in first. That changes the order of work below.

## Order of work, now that the gallery comes first

1. **Foundations, with nothing visible yet.** The manifest, the package format with its hashes, author signing and checking, the catalogue check, and the rules for which mark a plugin gets. Plus the `keevoro plugin` commands for developers (make a key, pack, sign, check).
2. **The sandbox.** Wasmtime, the publisher interface, and the host functions: network calls to declared hosts only, keys attached by Keevoro, a little storage, logging, and limits on time and memory.
3. **Packs.** The loader for data-only plugins, the template format, and the index format written down as a contract.
4. **The Cloudflare gallery.** The publisher component, the Worker it deploys, and one template. Link first, then password, then named people.
5. **The screens.** A Plugins page (installed, marks, switch on and off, remove), the install and consent screens, and Publish a gallery with its choices and warnings.
6. **Destinations as plugins,** proving the same machinery on the storage side by moving S3-compatible storage behind it.
7. **Native plugins and the developer kit.**

Each step is its own pull request and release. Steps 1 to 3 change nothing a person can see.

## Still open

- Where the catalogue's root key will physically live, and who holds the spare.
- Whether a cached answer from a Worker on a `workers.dev` address counts against the free plan's daily requests (needs a real test).
- How Cloudflare Access behaves for named people without your own domain (needs a real test).
