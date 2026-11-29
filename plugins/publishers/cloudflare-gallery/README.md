# Cloudflare gallery

Keevoro's publisher for galleries on Cloudflare. It puts a small Worker in front of a backup that is already in R2, so the pictures someone chose can be seen at a private address and nothing else in the bucket can.

- `src/` is the plugin, a WebAssembly component that runs in Keevoro's sandbox.
- `worker/` is the Worker it uploads, readable as it is.
- `plugin.wasm` is built from both by `cargo xtask gallery-plugin`, which also writes `built.toml` and `files.toml`.

What it makes in a Cloudflare account, what the API token needs, and how the password works are in [docs/gallery-cloudflare.md](../../../docs/gallery-cloudflare.md).
