# Sharing front-end code

Hangar owns the TypeScript source and behavior tests in `packages/core`.
Each app owns its settings, storage keys and UI. The package uses the host
app’s React and has no build or publish step.

## Drafts

Create one store per app in `src/lib/drafts.ts`. Keep the existing storage key
when switching an app to the package. For example, Hangar uses

```ts
import { createDrafts } from "../../packages/core/drafts.ts";

export const draftSettings = { storageKey: "hangar.drafts.v1" };
export const { useDraft, draftOf, putDraft, clearDraft, moveDraft, firstHandover } =
  createDrafts(draftSettings);
```

Each message box calls `useDraft(key)` with a stable chat or box ID. File
pickers use `putDraft(key, { files })`. A partial edit leaves other fields
alone. If a chat changes IDs, call `moveDraft`. If a send waits for an
acknowledgment, use `setText(current => afterSend(current, sent))` so new
typing survives.

The stored JSON maps IDs to `{ text, files?, at }`, with timestamps in
milliseconds. Loading keeps the newest 200 valid drafts within 30 days.
If storage is blocked or full, changes stay in memory until a write succeeds.
Tests can inject `storage` and `now` functions to simulate failures and restarts.

## Updating another app

1. Change the shared source and tests here. Run `npm test` and `npm run build`.
2. In the consuming app, pin a reviewed full Git commit. Export only
   `packages/core` from that commit, keeping the files together. Record the
   revision and a checksum, review the diff and commit the snapshot with
   its pin. Make fixes upstream.
3. Point the app binding at that snapshot. Run the same `drafts.test.mjs`
   suite with the binding and its expected storage key. Verify the checksum
   during tests and builds. Check switching chats, reloading and sending in
   a browser with sample data.

A snapshot keeps installs independent of Git access and works offline
after dependencies are installed. A Git dependency would install the root
app. A submodule needs a separate checkout, and publishing to a registry
would add a release step.
