import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { decide, defaults, fromInbox, hookSettings, HOUR, isQuiet, KINDS, noticeBook, plainText, readNotices, readSettings, type Kind, type NewNotice, type Notice, type NoticeSettings, type OwnKind } from "../src/lib/noticesCore.ts";
import { SOUNDS } from "../src/lib/chatSounds.ts";

const ON = { chime: true, chimeWaiting: true, popups: true };
const IDS = SOUNDS.map((s) => s.id);
const OWN = KINDS.map((k) => k.id).filter((k): k is OwnKind => k !== "claude-done" && k !== "claude-waiting");

/** A book that counts what it plays and shows. */
function setup(settings: NoticeSettings = defaults(ON), saved: string | null = null, looking = false) {
  const t = { now: new Date(2030, 0, 5, 12).getTime(), played: [] as string[], popups: [] as Notice[], saved: [] as Notice[], looking };
  let n = 0;
  const book = noticeBook({
    saved,
    save: (l) => (t.saved = l),
    settings: () => settings,
    now: () => t.now,
    newId: () => `n${++n}`,
    looking: () => t.looking,
    play: (sound, usual, volume) => t.played.push(`${sound}/${usual}/${volume}`),
    popup: (x) => t.popups.push(x),
  });
  return { book, t };
}
const event = (kind: OwnKind, key: string, more: Partial<NewNotice> = {}): NewNotice => ({ kind, key, title: "Notes", text: "text", open: { to: "crew" }, ...more });

// ---- one event, at most one sound ----

test("one event of any kind gives one sound and one Windows notification, however often it comes by", () => {
  for (const kind of OWN) {
    const { book, t } = setup();
    for (let i = 0; i < 5; i++) {
      book.raise(event(kind, "same"));
      book.sync("same", [event(kind, "same")]);
      t.now += 5000;
    }
    assert.equal(t.played.length, 1, kind);
    assert.equal(t.popups.length, kind === "assistant" ? 0 : 1, kind);
    assert.equal(book.get().length, 1, kind);
  }
});

test("an event is not announced again after a restart", () => {
  const { book, t } = setup();
  book.raise(event("chat-request", "request:1"));
  const again = setup(defaults(ON), JSON.stringify(t.saved));
  again.book.sync("request:", [event("chat-request", "request:1")]);
  assert.equal(again.t.played.length, 0);
  assert.equal(again.book.get()[0].read, false, "and it still waits");
});

test("several at the same moment make one sound", () => {
  const { book, t } = setup();
  for (const id of ["a", "b", "c"]) book.raise(event("tool-stopped", `tool:${id}`));
  assert.equal(t.played.length, 1);
  t.now += 1000;
  book.raise(event("tool-stopped", "tool:d"));
  assert.equal(t.played.length, 2);
});

/** Every file of Hangar's own window, without comments. */
function sources(): [string, string][] {
  const src = new URL("../src/", import.meta.url);
  return (readdirSync(src, { recursive: true }) as string[])
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f.replaceAll("\\", "/"), readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, "")]);
}

test("nothing but the rules plays a notification sound; the other callers are Play buttons", () => {
  const callers = sources().filter(([, text]) => /\b(playChime|playSound|playNotice)\b/.test(text)).map(([f]) => f);
  assert.deepEqual(callers.sort(), ["components/ChatSoundsCard.tsx", "lib/notices.ts", "lib/speech.ts", "views/NotificationsView.tsx", "views/SettingsView.tsx"]);
});

test("Hangar never announces what the hook announces", () => {
  for (const [file, text] of sources()) assert.equal(/kind: "claude-(done|waiting)"/.test(text), false, file);
  const mail = { id: "m1", at: 100, kind: "done", session_id: "s1", cwd: "", project: "notes", text: "Done" };
  const n = fromInbox(mail, 50, []);
  assert.deepEqual([n.kind, n.title, n.at, n.read], ["claude-done", "notes", 100_000, false]);
  assert.equal(fromInbox(mail, 100, []).read, true);
  assert.equal(fromInbox(mail, 50, ["m1"]).read, true);
});

// ---- which sound ----

interface Case { name: string; kind: "done" | "waiting"; set?: object; color?: string; colors?: Record<string, string>; quiet?: object; clock?: string; rest?: number; sound: string; volume?: number; popup: boolean }
const { cases } = JSON.parse(readFileSync(new URL("notices-cases.json", import.meta.url), "utf8")) as { cases: Case[] };

test("the same cases as the hook", () => {
  for (const c of cases) {
    const now = new Date(2030, 0, 5, ...((c.clock ?? "12:00").split(":").map(Number) as [number, number])).getTime();
    const s = defaults(ON);
    const kind: Kind = c.kind === "done" ? "claude-done" : "claude-waiting";
    Object.assign(s.kinds[kind], c.set);
    Object.assign(s.quiet, c.quiet, c.rest === undefined ? {} : { until: now + c.rest });
    const colors = c.colors ?? {};
    const got = decide(kind, s, now, c.color ? colors[c.color] : null, c.color ? null : colors.plain);
    assert.equal(got.sound, c.sound, c.name);
    assert.equal(got.popup, c.popup, c.name);
    if (c.sound) assert.equal(got.volume, c.volume, c.name);
  }
});

test("a friend's own sound goes first, and a mute silences it", () => {
  const s = defaults(ON);
  s.kinds["crew-message"].sound = "harp";
  const { book, t } = setup(s);
  book.raise(event("crew-message", "room:a:1", { own: "owl" }));
  t.now += 1000;
  book.raise(event("crew-message", "room:b:1"));
  t.now += 1000;
  s.kinds["crew-message"].muted = true;
  book.raise(event("crew-message", "room:c:1", { own: "owl" }));
  assert.deepEqual(t.played, ["owl/waiting/100", "harp/waiting/100"]);
  assert.equal(book.get().length, 3, "muted ones are still listed");
});

test("quiet: listed, but no sound and no Windows notification", () => {
  const s = defaults(ON);
  const { book, t } = setup(s);
  s.quiet.until = t.now + HOUR;
  book.raise(event("calendar", "calendar:1"));
  assert.deepEqual([t.played.length, t.popups.length, book.get().length], [0, 0, 1]);
  t.now += HOUR;
  assert.equal(isQuiet(s.quiet, t.now), false);
  book.raise(event("calendar", "calendar:2"));
  assert.deepEqual([t.played.length, t.popups.length], [1, 1]);
});

test("no Windows notification while you look at Hangar", () => {
  const { book, t } = setup(defaults(ON), null, true);
  book.raise(event("calendar", "calendar:1"));
  assert.deepEqual([t.played.length, t.popups.length], [1, 0]);
});

// ---- read marks ----

test("what was dealt with is read, the rest stays", () => {
  const { book, t } = setup();
  book.sync("request:", [event("chat-request", "request:1"), event("chat-request", "request:2")]);
  book.raise(event("calendar", "calendar:1"));
  book.sync("request:", [event("chat-request", "request:2")]);
  const unread = () => book.get().filter((n) => !n.read).map((n) => n.key).sort();
  assert.deepEqual(unread(), ["calendar:1", "request:2"]);
  book.read(book.get().find((n) => n.key === "calendar:1")!.id);
  assert.deepEqual(unread(), ["request:2"]);
  book.readAll();
  assert.deepEqual(unread(), []);
  assert.equal(t.played.length, 1, "marking makes no sound");
});

test("a room's newest message takes the place of its unread ones", () => {
  const { book } = setup();
  book.raise(event("crew-message", "room:a:1", { replaces: "room:a:" }));
  book.raise(event("crew-message", "room:b:1", { replaces: "room:b:" }));
  book.raise(event("crew-message", "room:a:2", { replaces: "room:a:" }));
  assert.deepEqual(book.get().map((n) => n.key), ["room:a:2", "room:b:1"]);
});

test("a reply is listed as one plain line", () => {
  assert.equal(plainText("## Done\n\n**What changed**\n- **Search** works, see [the page](http://example.com)\n- `npm test` passes\n"), "Done What changed Search works, see the page npm test passes");
  assert.equal(plainText("x".repeat(900)).length, 600);
});

test("the list stays short", () => {
  const { book } = setup();
  for (let i = 0; i < 250; i++) book.raise(event("update", `update:${i}`));
  assert.equal(book.get().length, 200);
  assert.equal(book.get()[0].key, "update:249");
});

// ---- saved choices ----

test("choices from before the page keep counting until something is changed there", () => {
  const off = readSettings(null, { chime: false, chimeWaiting: true, popups: false }, IDS);
  for (const k of KINDS) assert.deepEqual([off.kinds[k.id].muted, off.kinds[k.id].popup], [true, false], k.id);
  const quietWaits = readSettings(null, { ...ON, chimeWaiting: false }, IDS);
  assert.deepEqual([quietWaits.kinds["claude-done"].muted, quietWaits.kinds["claude-waiting"].muted], [false, true]);
  const on = readSettings(null, ON, IDS);
  assert.ok(KINDS.every((k) => !on.kinds[k.id].muted && on.kinds[k.id].sound === null));
});

test("damaged settings fall back part by part", () => {
  for (const raw of ["{", "[]", "7", '"x"', "null", '{"kinds":[],"quiet":"x"}']) assert.deepEqual(readSettings(raw, ON, IDS), defaults(ON), raw);
  const s = readSettings(JSON.stringify({ kinds: { calendar: { sound: "../x", volume: "loud", muted: 1, popup: false }, update: { sound: "owl", volume: 900 } }, quiet: { on: true, from: "25:00", to: "06:30", until: "x" } }), ON, IDS);
  assert.deepEqual(s.kinds.calendar, { sound: null, volume: 100, muted: false, popup: false, phone: true });
  assert.deepEqual(s.kinds.update, { sound: "owl", volume: 100, muted: false, popup: true, phone: true });
  assert.deepEqual(s.quiet, { on: true, from: "22:00", to: "06:30", until: 0 });
});

test("settings survive saving and reading", () => {
  const s = defaults(ON);
  s.kinds["codex-done"] = { sound: "none", volume: 35, muted: true, popup: false, phone: false };
  s.quiet = { on: true, from: "21:15", to: "08:00", until: 5 };
  assert.deepEqual(readSettings(JSON.stringify(s), { chime: false, chimeWaiting: false, popups: false }, IDS), s);
});

test("a damaged list loses only its damaged notices", () => {
  assert.deepEqual(readNotices("{"), []);
  assert.deepEqual(readNotices('{"a":1}'), []);
  const good: Notice = { id: "a", key: "k", kind: "update", at: 1, title: "t", text: "x", open: { to: "update" }, read: false };
  assert.deepEqual(readNotices(JSON.stringify([null, 3, { id: "b" }, { ...good, kind: "gone" }, { ...good, open: { to: "nowhere" } }, good])), [good]);
});

test("notify.json keeps the switches older hooks read", () => {
  const s = defaults({ chime: true, chimeWaiting: false, popups: false });
  const file = hookSettings(s, "glass", { red: "owl" });
  assert.deepEqual(file.phone, { "claude-done": true, "claude-waiting": true, "codex-done": true, "codex-waiting": true });
  assert.deepEqual({ ...file, kinds: 0, quiet: 0, phone: 0 }, { phone: 0, chime: true, chime_waiting: false, style: "glass", toast: false, colors: { red: "owl" }, kinds: 0, quiet: 0 });
  assert.deepEqual(Object.keys(file.kinds), ["done", "waiting"]);
});
