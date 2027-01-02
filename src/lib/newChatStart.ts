// "Start a new chat" on another page: Chats opens with New chat on this folder. What to say goes in
// New chat's own draft (drafts.ts), so nothing is sent until you press Start chat.
let waiting: string | null = null;

export const startIn = (folder: string) => void (waiting = folder);
/** The folder asked for, or null when New chat wasn't asked for. Reading it changes nothing. */
export const startFolder = () => waiting;
export const started = () => void (waiting = null);
