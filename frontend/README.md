# Eardrop frontend

Preact + TypeScript + Vite, running in Tauri's webview. No WASM: React
components run on `preact/compat`, which is what Radix, Tiptap and
react-router expect.

```sh
pnpm install
pnpm dev          # Vite on :1420 (inside Tauri: `tauri dev`)
pnpm build        # tsc -b && vite build → dist, which Tauri bundles
pnpm test         # vitest, 1106 tests
pnpm mock         # the visual harness at /mock.html (fake IPC, many ?case=)
```

The Tauri side is configured in `../src-tauri/tauri.conf.json`
(`beforeDevCommand`, `frontendDist: ../frontend/dist`). Build the whole app with
`../frontend/node_modules/.bin/tauri build`, or `../scripts/build-dmg.sh`.

`preview.html` is a second entry for test installs: the real app with a small
in-memory demo library standing in for the backend. The shipped `index.html`
never loads it.

`src-tauri/src/*` is imported by two tests (`?raw`) to check the TS constants
against the Rust ones; keep those paths in mind when moving files.
