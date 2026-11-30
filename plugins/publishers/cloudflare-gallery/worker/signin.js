// The page a gallery with a shared password shows before it is given.
//
// It is served under the same content security policy as the gallery, so
// it has no script or style written into it: the page loads its script and
// its style from the gallery's own address ({base} is filled in with it),
// and the form is sent by that script, never by the browser, because the
// policy allows no form to send anything. Nothing here comes from anywhere
// else, not even a font.

export const SIGN_IN_PAGE = `<!doctype html>
<html lang="en-GB">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>This gallery has a password</title>
<link rel="stylesheet" href="{base}_signin.css">
<script src="{base}_signin.js" defer></script>
</head>
<body>
<main>
<h1>This gallery has a password</h1>
<p>Whoever shared it with you will know it.</p>
<form id="sign-in" data-to="{base}_signin">
<label for="password">Password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required autofocus>
<button type="submit">Open the gallery</button>
<p id="said" role="status" aria-live="polite"></p>
</form>
</main>
</body>
</html>
`

export const SIGN_IN_SCRIPT = `'use strict'
const form = document.getElementById('sign-in')
const said = document.getElementById('said')
form.addEventListener('submit', async (event) => {
  event.preventDefault()
  const button = form.querySelector('button')
  button.disabled = true
  said.textContent = ''
  try {
    const answer = await fetch(form.dataset.to, {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'content-type': 'text/plain;charset=utf-8' },
      body: document.getElementById('password').value,
    })
    if (answer.status === 204) {
      location.reload()
      return
    }
    said.textContent = answer.status === 429
      ? 'That was too many tries. Please wait 15 minutes, then try again.'
      : 'That isn’t the password. Please try again.'
  } catch {
    said.textContent = 'The gallery couldn’t be reached. Please try again.'
  }
  button.disabled = false
})
`

export const SIGN_IN_STYLE = `:root { color-scheme: light dark; --text: #1d1d1f; --back: #ffffff; --soft: #6e6e73; --accent: #0066cc; --on-accent: #ffffff; --line: #d2d2d7; }
@media (prefers-color-scheme: dark) { :root { --text: #f5f5f7; --back: #000000; --soft: #a1a1a6; --accent: #2997ff; --on-accent: #000000; --line: #424245; } }
* { box-sizing: border-box; }
body { margin: 0; min-height: 100vh; display: grid; place-items: center; background: var(--back); color: var(--text);
  font: 17px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
main { width: min(100% - 32px, 360px); }
h1 { font-size: 28px; line-height: 1.2; margin: 0 0 8px; font-weight: 600; }
p { color: var(--soft); margin: 0 0 24px; }
label { display: block; font-weight: 600; margin-bottom: 6px; }
input { width: 100%; font: inherit; padding: 10px 12px; border: 1px solid var(--line); border-radius: 10px; background: var(--back); color: var(--text); }
input:focus-visible, button:focus-visible { outline: 3px solid var(--accent); outline-offset: 2px; }
button { margin-top: 16px; width: 100%; font: inherit; font-weight: 600; padding: 10px 12px; border: 0; border-radius: 10px; background: var(--accent); color: var(--on-accent); cursor: pointer; }
button:disabled { opacity: 0.6; }
#said { margin: 16px 0 0; min-height: 1.5em; color: var(--text); }
`
