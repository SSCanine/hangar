// "Share with" in New chat: shares a chat with Crew friends as soon as it exists.
import type { ChatRef } from "./crew";
import type { ChatSession } from "./types";

export interface NewShare {
  peers: string[];
  title: string;
}

/** The chat once it can be shared: a friend reads it by its session id, which a new one gets a moment later. */
export async function whenReady(id: string, list: () => Promise<ChatSession[]>, wait: (ms: number) => Promise<unknown>, tries = 40): Promise<ChatRef> {
  for (let i = 0; i < tries; i++) {
    const c = (await list().catch(() => [])).find((x) => x.id === id);
    if (c && (c.session_id || id.startsWith("codex:"))) return { id: c.id, session_id: c.session_id, cwd: c.cwd, name: c.name };
    await wait(750);
  }
  throw new Error("It took too long to start.");
}
