// The read-aloud queue: one voice at a time, for the whole window. A reply that finishes while another
// is being read waits its turn; a play button you press goes first, and what it cut in on carries on
// afterwards from the sentence it was at. It lives outside React, so leaving a chat or a page never
// loses it. Pure (no Tauri, no store, no audio) so tests/speechCore.test.ts can run it: speech.ts
// hands it the voice.

/** What is being read: named in the title bar, with the chat to open from there. */
export interface SpeechSource {
  /** The chat's name, or what else is being read ("Assistant", "Voice preview"). */
  label: string;
  /** The chat it came from (the store's `chatFocus` shape), to open it from the title bar. */
  chat?: { id: string; session_id?: string; name?: string; cwd?: string };
}

/** One reply waiting to be read. */
export interface Waiting {
  key: string;
  source: SpeechSource | null;
}

/** What is being read right now and what comes after it. A new object on every change. */
export interface Reading {
  /** The reply being read; null when nothing is. */
  key: string | null;
  /** Its first line is still being prepared. */
  loading: boolean;
  /** Held: it carries on from the same place. */
  paused: boolean;
  source: SpeechSource | null;
  /** The replies after it, next one first. */
  queue: Waiting[];
}

/** One line and the pause after it in ms. */
type Said = { text: string; pause: number };

/** A reply that is still being written. Reading starts with its first line and goes on as more come. */
export interface Live {
  readonly lines: readonly Said[];
  readonly ended: boolean;
  add(more: Said[]): void;
  end(): void;
  /** Hear every change. */
  on(l: () => void): () => void;
}

export function liveText(): Live {
  const lines: Said[] = [];
  let ended = false;
  const listeners = new Set<() => void>();
  const tell = () => [...listeners].forEach((l) => l());
  return {
    lines,
    get ended() {
      return ended;
    },
    add(more) {
      if (ended || !more.length) return;
      lines.push(...more);
      tell();
    },
    end() {
      ended = true;
      tell();
    },
    on(l) {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
  };
}

/** The text to read, a way to get it once its turn comes near (a brief that is still being made), or
 *  one that is still being written. */
export type Text = string | (() => Promise<string>) | Live;

/** "next" waits its turn behind everything else; "now" is a button you pressed. */
export type When = "next" | "now";

/** One piece of speech while it plays. */
export interface Clip {
  /** Settles when it has played to its end, failed, or was stopped. */
  done: Promise<void>;
  pause(): void;
  resume(): void;
  stop(): void;
}

/** What the queue needs to make sound. */
export interface Voice<S> {
  /** The text as lines, each with the pause after it in ms. */
  script(text: string): Said[];
  synth(line: string): Promise<S>;
  play(sound: S, key: string): Clip;
  wait(ms: number): Promise<void>;
  /** How many lines to have ready beyond the one playing. */
  ahead: number;
  failed(e: unknown): void;
}

interface Job extends Waiting {
  text: Text;
  /** It reads itself; nobody pressed play. */
  auto: boolean;
  /** The line it is at, so a reply that was cut in on carries on from there. */
  at: number;
}

const SILENT: Reading = { key: null, loading: false, paused: false, source: null, queue: [] };

export function speechQueue<S>(voice: Voice<S>) {
  let state = SILENT;
  let now: Job | null = null;
  let queue: Job[] = [];
  let loading = false;
  let paused = false;
  /** Rises when the reply being read ends early; its loop then stops by itself. */
  let run = 0;
  let clip: Clip | null = null;
  /** Loops held by Pause. */
  let held: (() => void)[] = [];
  const listeners = new Set<() => void>();

  function changed() {
    state = now
      ? { key: now.key, loading, paused, source: now.source, queue: queue.map(({ key, source }) => ({ key, source })) }
      : SILENT;
    for (const l of [...listeners]) l();
  }

  const release = () => {
    const waiting = held;
    held = [];
    waiting.forEach((go) => go());
  };

  /** Ends the reply being read, without starting another. */
  function cut() {
    run++;
    now = null;
    loading = paused = false;
    const playing = clip;
    clip = null;
    playing?.stop();
    release();
  }

  /** Starts the next reply when nothing is being read. */
  function pump() {
    if (!now && queue.length) {
      now = queue.shift()!;
      loading = true;
      void read(now, ++run);
    }
    changed();
  }

  async function read(job: Job, my: number) {
    let unhear = () => {};
    try {
      const live = typeof job.text === "object" ? job.text : null;
      let lines: readonly Said[];
      if (live) lines = live.lines;
      else {
        const text = typeof job.text === "function" ? await job.text() : (job.text as string);
        if (my !== run) return;
        job.text = text;
        lines = voice.script(text);
      }
      // Lines are prepared in order, one request at a time, up to `ahead` beyond the one playing.
      const ready: Promise<S>[] = [];
      const first = job.at;
      const prepare = (upTo: number) => {
        while (first + ready.length <= Math.min(upTo, lines.length - 1)) {
          const line = lines[first + ready.length].text;
          const before: Promise<unknown> = ready.length ? ready[ready.length - 1].catch(() => {}) : Promise.resolve();
          const next = before.then(() => {
            if (my !== run) throw new Error("stopped");
            return voice.synth(line);
          });
          next.catch(() => {}); // a line that is never played must not raise an unhandled error
          ready.push(next);
        }
      };
      // A line that comes in while another plays is prepared right away.
      if (live) unhear = live.on(() => void (my === run && prepare(job.at + voice.ahead)));
      for (; ; job.at++) {
        while (live && !live.ended && job.at >= lines.length) {
          await new Promise<void>((go) => {
            const off = live.on(() => (off(), go()));
          });
          if (my !== run) return;
        }
        if (job.at >= lines.length) break;
        prepare(job.at + voice.ahead);
        const sound = await ready[job.at - first];
        if (paused && my === run) await new Promise<void>((go) => held.push(go));
        if (my !== run) return;
        if (loading) {
          loading = false;
          changed();
        }
        clip = voice.play(sound, job.key);
        await clip.done;
        if (my !== run) return;
        clip = null;
        if (lines[job.at].pause) await voice.wait(lines[job.at].pause);
        if (my !== run) return;
      }
    } catch (e) {
      if (my === run) voice.failed(e);
    } finally {
      unhear();
    }
    if (my !== run) return;
    cut();
    pump();
  }

  /** Skips what is being read; the next reply in the queue starts. */
  function skip() {
    if (!now) return;
    cut();
    pump();
  }

  return {
    get: (): Reading => state,
    /** Hear every change. */
    on(l: () => void): () => void {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
    /** Reads a reply. "next": after everything already waiting, and a reply that is being read or
     *  waiting already is not added twice. "now": at once; pressed again for the reply being read, it
     *  stops it. */
    say(key: string, text: Text, source: SpeechSource | null, when: When) {
      const waiting = queue.find((j) => j.key === key);
      if (when === "next") {
        if (now?.key === key || waiting) return;
        queue.push({ key, text, source, auto: true, at: 0 });
        return pump();
      }
      if (now?.key === key) return skip();
      queue = queue.filter((j) => j !== waiting);
      if (now) {
        queue.unshift(now);
        cut();
      }
      queue.unshift(waiting ? { ...waiting, auto: false } : { key, text, source, auto: false, at: 0 });
      pump();
    },
    pause() {
      if (!now || paused) return;
      paused = true;
      clip?.pause();
      changed();
    },
    resume() {
      if (!now || !paused) return;
      paused = false;
      clip?.resume();
      release();
      changed();
    },
    skip,
    /** Takes one waiting reply out of the queue. */
    drop(key: string) {
      queue = queue.filter((j) => j.key !== key);
      changed();
    },
    /** You wrote to this chat again: its replies that read themselves and have not started yet are
     *  old news. One that is speaking plays on, and so does anything you pressed play on. */
    movedOn(chat: string, session?: string) {
      const old = (j: Job) => {
        const c = j.source?.chat;
        return j.auto && j.key.startsWith("inbox:") && j.at === 0 && !!c && [c.id, c.session_id].some((x) => !!x && (x === chat || x === session));
      };
      queue = queue.filter((j) => !old(j));
      if (now && loading && old(now)) return skip();
      changed();
    },
    /** Empties the queue; what is being read plays on. */
    clear() {
      queue = [];
      changed();
    },
    /** Stops everything. */
    stop() {
      queue = [];
      cut();
      changed();
    },
  };
}

/** What a chat's speaker button shows: it is being read, held, or waiting (1 = next). Null: neither. */
export function chatReading(r: Reading, c: { id: string; session_id?: string }): "loading" | "playing" | "paused" | number | null {
  const mine = (s: SpeechSource | null) => !!s?.chat && (s.chat.id === c.id || (!!c.session_id && s.chat.session_id === c.session_id));
  if (r.key !== null && mine(r.source)) return r.paused ? "paused" : r.loading ? "loading" : "playing";
  const at = r.queue.findIndex((w) => mine(w.source));
  return at < 0 ? null : at + 1;
}

/** The play button key of one reply in a chat. A chat shows only its newest messages (tool steps
 *  included), so a reply's place in that list moves every time the chat grows; its timestamp does
 *  not. The place is only used when a message has no timestamp. */
export function replyKey(chatId: string, at: string, index: number): string {
  return at ? `chat:${chatId}:${at}` : `chat:${chatId}:#${index}`;
}
