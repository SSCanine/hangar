import { createDrafts } from "../../packages/core/drafts.ts";
export { afterSend } from "../../packages/core/draftsCore.ts";

export const draftSettings = { storageKey: "hangar.drafts.v1" };
export const { draftOf, putDraft, clearDraft, moveDraft, useDraft, firstHandover } = createDrafts(draftSettings);
