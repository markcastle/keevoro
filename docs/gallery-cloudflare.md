# A gallery on Cloudflare

Keevoro's Cloudflare gallery shows pictures you choose from a backup that is already in Cloudflare R2, at an address of its own, and nothing else in the bucket. This page says what it makes in your Cloudflare account, what the API token it asks for must allow and why, what it may cost, what the gallery will and will not hand to a visitor, how the password works, and how taking it down works.

**Where this stands.** The publisher, the Worker it uploads and the Rust that runs them are built and tested (step 4 of [plugins.md](plugins.md)). So are the app's screens: Share a gallery, on the backup screen, chooses what to show and publishes it, and `keevoro gallery` does the same at the command line. Everything below about Cloudflare's API was **checked against Cloudflare's documentation, not yet against a real account**; the list at the end says what still needs a real account.

## What it makes in your Cloudflare account

One Worker, called `keevoro-` and the gallery's name, such as `keevoro-family-photos`. A Worker is a small program that Cloudflare runs for you. This one:

- is given your backup's bucket directly (Cloudflare calls this a *binding*), so the bucket stays private and nothing in it gets an address of its own;
- carries the gallery's pages, styles and list as its *static assets*, files Cloudflare keeps with the Worker and hands out itself, so they never go into your backup's bucket;
- answers at an address on your account's `workers.dev` name, so you need no domain of your own: `https://keevoro-family-photos.your-name.workers.dev/` followed by a long random part.

Publishing does this, in order, and says each step on the screen:

1. **Checking your Cloudflare account.** It looks up your account's `workers.dev` name. If the account has never had one, it gives it one: the name in the plugin's settings, or `gallery-` and eight random letters and numbers. This name is for your whole account and stays even when the gallery is taken down (see "Taking it down").
2. **Finding your backup's bucket.** It checks the bucket is there. Nothing in it is read.
3. It checks that no Worker of the same name exists that Keevoro did not make. One that does is never replaced: Keevoro says so and stops.
4. **Preparing the gallery's pages.** The template's files, `gallery.json` and the list of chosen pictures, and the gallery's *routes*: which addresses may be answered from the backup, and with which file.
5. **Uploading the gallery's pages.** Only files Cloudflare does not already have are sent, so publishing again after a small change sends little.
6. **Putting the gallery's Worker in place**, with its code, its bindings and how its files are served.
7. **Switching on its address** on `workers.dev`.

Publishing again does the same and keeps the same address: the random part is made once by Keevoro and kept with the gallery. Every step can be repeated safely, so a publish that was stopped part-way is finished by pressing Publish again.

## The API token

Keevoro asks for a Cloudflare API token, kept in your computer's keychain like your storage keys. The plugin never sees it: Keevoro adds it to each request after the request has left the plugin, and only to requests to `api.cloudflare.com`.

Make one in the Cloudflare dashboard under **My Profile, API Tokens, Create Token, Custom token**, and give it exactly these:

| Permission | Why it is needed |
| --- | --- |
| **Account, Workers Scripts, Edit** | To make, update and remove the gallery's Worker, upload its pages, switch on its `workers.dev` address, and look up or create your account's `workers.dev` name. |
| **Account, Workers R2 Storage, Read** | To check your backup's bucket is there before the Worker is pointed at it. The token cannot change or delete anything in R2. |

Under **Account Resources**, choose the one account your backup is in. Nothing under Zone Resources is needed. The token reads no file in your bucket: the Worker reads previews through its binding, inside Cloudflare.

You also give the plugin your **Cloudflare account ID** (32 letters and numbers, on your account's home page in the dashboard) and, if your bucket keeps its data in the European Union, say so in "Where the bucket keeps its data".

## What it may cost

What [plugins.md](plugins.md#what-a-gallery-costs-the-person) says holds here, and Cloudflare's own pages are the ones to trust: [Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/) and [R2 pricing](https://developers.cloudflare.com/r2/pricing/). In short, with this gallery:

- **Storage:** nothing added. The previews are the ones already in your backup, and the pages and lists are static assets of the Worker, not files in R2.
- **Sending pictures to visitors:** R2 never charges for that.
- **Pages, styles and lists** (with "anyone with the link") are static assets, which Cloudflare's pricing page says are free and do not count as Worker requests.
- **Each picture** a visitor's browser does not already have runs the Worker once and reads R2 once. Previews never change, so each is sent with an instruction to keep it for a year, and a browser asks for each picture once, not on every visit. On the free Workers plan the Worker runs at most 100,000 times a day; after that the gallery pauses until midnight UTC, and nobody is charged.
- **With a password,** every request, pages included, runs the Worker first, so a visit counts a few more requests than without one.

The Worker does as little as it can on each request: one small route file, kept in memory once read, and one read from R2. It uses no paid product.

## What the Worker will and will not hand over

Every answer carries the gallery's headers (`GALLERY_HEADERS` in `crates/keevoro-plugin`): a content security policy that lets the page load from the gallery's own address and nowhere else, and the rest listed in [gallery-templates.md](gallery-templates.md#the-rules-a-template-must-keep).

It **will** hand over, at `/<link>/`:

- the template's files, `gallery.json` and the list of chosen pictures;
- each preview of a chosen picture: the small one, the large one, a video's still and its playable copy, with a year's keeping, its `etag` (so a browser that has it is told so), and parts of a video as a browser asks for them while playing;
- the original of a chosen picture, **only if you allowed downloads**, as a download under its own name. Originals carry where and when a picture was taken, if the camera recorded it.

It **will not** hand over:

- anything without the link: every other address gets the same plain "Not found", which says nothing about what is there;
- any preview or original that was not chosen, even one whose name is a neighbour of a chosen one, such as `IMG_0049.jpg` beside `IMG_0048.jpg`: it answers "Not found" as if there were nothing;
- the gallery's routes, the list of what is behind each address, which only the Worker reads;
- anything at all, with a password, until it is given.

It keeps no record of visitors, sends nothing anywhere, and the Worker is uploaded with Cloudflare's logs and Logpush switched off.

### How it knows what was chosen

Keevoro writes the gallery's routes: for each address the site may answer, such as `previews/thumb/9f2c4be1a07d33e8.webp`, the file in your backup behind it. They are split into small files by a hash of the address (at most 256 files, about 200 routes in each), uploaded as static assets the Worker can read and visitors cannot. When a picture is asked for, the Worker works out which route file the address is in, reads that one file once and keeps it in memory, and answers only if the address is listed exactly. Anything else gets "Not found". There is no pattern to guess: an address is either listed or it is not.

## Anyone with the link

The address ends in 22 random letters and numbers, 128 random bits made by Keevoro from your computer's random number generator, the same strength as a backup's private index. It is kept with the gallery, so publishing again never changes the link people already have. A stranger cannot list a Worker's files and cannot guess the link; anyone you share the link with can share it further.

## A shared password

Keevoro never keeps your gallery's password, and the Worker is never given it. Both keep only a scrambled form:

```text
pbkdf2-sha256$30000$<salt>$<hash>
```

That is PBKDF2 with HMAC-SHA-256, **30,000 rounds**, a **16-byte salt** made fresh each time a password is set, and a **32-byte** result, the salt and hash written in base64url. Keevoro asks for at least 8 characters. The scrambled form is given to the Worker as a *secret*, which Cloudflare’s dashboard does not show again once it is saved.

- **Signing in.** A visitor without a cookie sees a small page asking for the password. It follows the same content security policy as the gallery: its script and style come from the gallery's own address, nothing is written into the page, and the password is sent by that script to the gallery itself. The Worker scrambles the guess the same way with the Web Crypto built into every Worker and compares the two in constant time.
- **Staying signed in.** A right guess gets a cookie, `__Host-keevoro`, marked HttpOnly (scripts cannot read it), Secure (sent only over https) and SameSite=Lax, that lasts **30 days**. It holds when it runs out and a signature (HMAC-SHA-256) over that and the gallery's link. The key it is signed with is made from 32 random bytes kept by the plugin and the scrambled password together, so **setting a new password signs everyone out**. Publishing again with the same password does not. Taking the gallery down throws the random key away.
- **Wrong guesses.** After **5 wrong guesses** from one address, that address waits **15 minutes**, even for the right password. This needs no paid product.

**How strong that is, honestly.** The limit on guesses is counted by each copy of the Worker in Cloudflare's memory, and Cloudflare runs many copies in many places, so someone determined, guessing from many addresses at once, gets more tries than five every 15 minutes. What bounds them in the end is the free Workers plan itself: at most 100,000 requests a day reach the Worker, guesses included. A password of three or four ordinary words is far beyond that; a short or common one is not. The 30,000 rounds keep each sign-in within the 10 ms of work Cloudflare's free plan allows a request (about 4 ms on the test computer, in Cloudflare's runtime under Miniflare); more rounds would make signing in fail on that plan. Rounds only matter if the scrambled form leaked, and then they slow guessing rather than prevent it.

## Taking it down

One button. Keevoro deletes the gallery's Worker, and with it the Worker's code, its pages and lists, its route files and its `workers.dev` address, and forgets the random key it signed cookies with. It never touches your backup, its bucket or anything in it, and it never touches a Worker it did not make. Your account's `workers.dev` name stays: it is shared by every Worker in the account, costs nothing, and removing it could break another Worker you make later. A gallery taken down and published again gets the same link, and everyone has to give the password again.

### Resetting Keevoro while a gallery is up

Resetting Keevoro (Settings, Advanced, or `keevoro reset`) puts it back as it was when first installed, so it forgets every gallery, what the plugin kept about each, and your Cloudflare API token. After that it could never take a gallery down for you. So while one is up, Reset says so first, naming each and its address, and offers:

- **Take it down and reset**: each gallery is taken down as above, then Keevoro resets. If one can't be taken down (Cloudflare out of reach, or the token refused), nothing is reset, and you can try again, reset and leave it up, or cancel.
- **Reset and leave it up**: Keevoro resets and the gallery stays visible to anyone with the link. To take it down yourself later, delete its Worker in Cloudflare's dashboard, under Workers & Pages. The Worker is called `keevoro-` and then the gallery's name, `keevoro-family-photos` say, and Reset says the exact name. Your bucket is not part of it and is never touched.

Whether a gallery is up is read from what Keevoro kept on this computer, without asking Cloudflare. With no gallery up, Reset is as it always was. On the command line, `keevoro reset` stops while a gallery is up until it is given `--take-down-galleries` or `--leave-galleries-up`.

## What is kept on your computer

- The API token, in the keychain, as `plugin:com.keevoro.publisher.cloudflare-gallery:token`.
- The gallery's link, in `galleries.json` in Keevoro's data folder.
- The plugin's own notes for each backup, in `plugin-state/com.keevoro.publisher.cloudflare-gallery/` in the same folder: the Worker's name, your `workers.dev` name, the gallery's address and the random key cookies are signed with.

## Cloudflare's API, as used

Every call goes to `https://api.cloudflare.com/client/v4`, with your token unless it says otherwise. **All of it was checked against Cloudflare's documentation, not yet against a real account.** "API reference" names the operation as Cloudflare's [API reference](https://developers.cloudflare.com/api/) (its OpenAPI description) titles it; the permissions are the ones it lists for that operation, in the dashboard's words.

| Call | What for | Token permission | Documentation |
| --- | --- | --- | --- |
| `GET /accounts/{account_id}/workers/subdomain` | Learn the account's `workers.dev` name (`result.subdomain`) | Workers Scripts Read or Edit | API reference: Get a Workers Subdomain |
| `PUT /accounts/{account_id}/workers/subdomain` with `{"subdomain"}` | Give the account a name, only if it has none | Workers Scripts Edit | API reference: Create a Workers Subdomain |
| `GET /accounts/{account_id}/r2/buckets/{bucket_name}`, with `cf-r2-jurisdiction: eu` for a bucket in the EU | Check the bucket is there | Workers R2 Storage Read (see below) | API reference: Get Bucket |
| `GET /accounts/{account_id}/workers/scripts/{script_name}/subdomain` | Whether a Worker of that name exists, and whether its address is on (`result.enabled`) | Workers Scripts Read or Edit | API reference: Get Worker Script Subdomain |
| `POST /accounts/{account_id}/workers/scripts/{script_name}/assets-upload-session` with `{"manifest": {"/path": {"hash", "size"}}}` | Start uploading static assets; answers `result.jwt` (an upload token valid for an hour) and `result.buckets` (the hashes to send, in groups), or a completion token at once when nothing is missing | Workers Scripts Edit | [Direct Upload](https://developers.cloudflare.com/workers/static-assets/direct-upload/); API reference: Create Worker Assets Upload Session |
| `POST /accounts/{account_id}/workers/assets/upload?base64=true`, `multipart/form-data`, one part per file named by its hash, its contents in base64 and its `Content-Type` the one it is served with; `Authorization: Bearer` the upload token, **not** your token | Upload the files Cloudflare asked for; the last answers 201 with the completion token | (the upload token) | [Direct Upload](https://developers.cloudflare.com/workers/static-assets/direct-upload/); [API reference: Upload Worker Assets](https://developers.cloudflare.com/api/resources/workers/subresources/assets/subresources/upload/methods/create/) |
| `PUT /accounts/{account_id}/workers/scripts/{script_name}`, `multipart/form-data`: a `metadata` part (JSON) and the modules `gallery.js`, `signin.js` and `headers.js` (`application/javascript+module`) | Put the Worker in place. `metadata` has `main_module`, `compatibility_date` (`2026-06-01`), `bindings` (`assets` as `ASSETS`; `r2_bucket` as `BACKUP` with `bucket_name` and, for the EU, `jurisdiction`; `plain_text` `GALLERY`; with a password, `secret_text` `PASSWORD` and `COOKIE_KEY`), `assets.jwt` (the completion token), `assets.config` (`html_handling: auto-trailing-slash`, `not_found_handling: none`, `run_worker_first`, `_headers`), `observability.enabled: false`, `logpush: false` and `tags` | Workers Scripts Edit | [API reference: Upload Worker](https://developers.cloudflare.com/api/resources/workers/subresources/scripts/methods/update/); [Direct Upload](https://developers.cloudflare.com/workers/static-assets/direct-upload/) |
| `POST /accounts/{account_id}/workers/scripts/{script_name}/subdomain` with `{"enabled": true, "previews_enabled": false}` | Switch on its `workers.dev` address, without preview addresses | Workers Scripts Edit | API reference: Update Worker Script Subdomain |
| `DELETE /accounts/{account_id}/workers/scripts/{script_name}` | Take the gallery down | Workers Scripts Edit | API reference: Delete Worker |

`run_worker_first` is `["/<link>/previews/*", "/<link>/originals/*", "/_keevoro/*"]` for anyone with the link, so pages and lists are served before the Worker runs and only pictures go through it, and `true` with a password, so nothing is served before the Worker has checked it. The limits it keeps within are the free plan's, from [Workers limits](https://developers.cloudflare.com/workers/platform/limits/): 20,000 static asset files per Worker version, 25 MiB each, 10 ms of work per request, 100,000 requests a day.

What Keevoro relies on that the documentation does **not** say, or says only in part:

- **How files are named.** The documentation says only "the hash of the file". The plugin names each the way Cloudflare's own `wrangler` does: the first 32 hexadecimal characters of the BLAKE3 hash of the file's contents in base64 followed by its ending.
- **Splitting a group.** A group of files larger than 10 MB is sent in more than one upload; the documentation does not say whether a group must go in one.
- **Error codes.** The plugin reads 401 and 403 (and codes 10000, 9109, 9106, 6003) as the token refused, 7000 and 7003 as an account ID Cloudflare does not know, 404 or 10006 from the bucket as no such bucket, 404 or 10007 as "no such Worker" or "no `workers.dev` name yet", 429 as "slow down", any status of 500 or more as Cloudflare's own problem, and words containing "limit" or "exceed" as the plan's limits. These codes are Cloudflare's usual ones but are not listed for these endpoints.
- **The R2 permission.** The API's description lists no permission for Get Bucket (it lists Workers R2 Storage Read or Write for listing buckets). Whether uploading a Worker with an R2 binding also needs an R2 permission is not said.
- **Reading route files.** The Worker reads `/_keevoro/routes/*` through its `ASSETS` binding while those addresses are listed in `run_worker_first`. This works in Cloudflare's runtime as Miniflare runs it; it is not stated for the real service.

## Before trusting it with a real account

Try each of these once, on a spare account or a spare bucket, with made-up pictures:

- [ ] Make a token with only the two permissions above, for one account, and publish with it. If any call is refused, note which and with what code.
- [ ] Publish on an account that has never had a `workers.dev` name. Check what `GET .../workers/subdomain` answers first (status and error code), and that the new name works. Cloudflare says a new name can take a while to start answering.
- [ ] Check the assets upload: that the manifest's hashes, named the way above, are accepted, and what happens when a group is split.
- [ ] Open the address. Check the pages and lists arrive without running the Worker (the Worker's request count in the dashboard should rise only for pictures), and carry every header in `GALLERY_HEADERS`.
- [ ] Ask for `/_keevoro/routes/0.json`, with and without the link, and for a picture that was not chosen: each must be "Not found".
- [ ] Play a video and check it plays and seeks (range requests), and that a second visit fetches no picture again (the browser's own cache).
- [ ] With a password: sign in, check the cookie's flags in the browser, guess wrong six times from one address, then publish with a new password and check you are signed out.
- [ ] Publish with a bucket in the European Union.
- [ ] Take it down and check, in the dashboard, that the Worker is gone and the bucket is untouched.
- [ ] Look at the dashboard's Worker settings and check that logs and Logpush are off.
- [ ] Whether a cached answer still counts against the free plan's 100,000 a day (from [plugins.md](plugins.md#still-open)).
