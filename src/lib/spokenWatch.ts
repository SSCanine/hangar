// Which finished reply answers what you said out loud. A message spoken while the chat is busy waits
// in line, so the next reply can still belong to the message before it.

interface Spoken {
  /** When to stop waiting (ms). */
  until: number;
  /** Its words, when it waits in line. */
  queued?: string;
  /** When it was said (ms). */
  at: number;
  /** Replies passed over so far. */
  passed: number;
}

/** After this many replies that seem to be for something else, the next one is read anyway: the check
 *  can be wrong, and hearing one reply too many beats never hearing the answer. */
const PASS_MAX = 5;

export function spokenWatch(ttl: number) {
  const chats = new Map<string, Spoken[]>();
  return {
    said(session: string, queued: string | null | undefined, now: number, at = now) {
      if (!session) return;
      chats.set(session, [...(chats.get(session) ?? []), { until: now + ttl, queued: queued || undefined, at, passed: 0 }]);
    },
    /** Whether anything said to this chat is still waiting for its answer. */
    waiting(session: string | undefined, now: number) {
      return !!chats.get(session ?? "")?.some((s) => s.until > now);
    },
    /** True when this reply answers something you said. `answers` tells whether the reply came after
     *  those words, said at that time. Call it for one reply at a time, in order. */
    async take(session: string | undefined, now: number, answers: (said: string, at: number) => Promise<boolean>): Promise<boolean> {
      const id = session ?? "";
      const mine = (chats.get(id) ?? []).filter((s) => s.until > now);
      const left: Spoken[] = [];
      let read = false;
      for (const s of mine) {
        if (!s.queued || s.passed >= PASS_MAX || (await answers(s.queued, s.at).catch(() => true))) read = true;
        else left.push({ ...s, passed: s.passed + 1 });
      }
      // Something said in the meantime stays.
      const added = (chats.get(id) ?? []).filter((s) => s.until > now && !mine.includes(s));
      if (left.length + added.length) chats.set(id, [...left, ...added]);
      else chats.delete(id);
      return read;
    },
  };
}
