// Crew: the Rust commands behind the Crew page, typed. Outside Tauri a small mock answers so the
// page can be previewed in a browser.
import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "./api";
import type { CrewFolders, FolderCopy, FolderItem } from "./crewFolders";

export interface CrewStatus {
  enabled: boolean;
  running: boolean;
  /** Why it is on but not running. */
  error?: string;
  id?: string;
  name?: string;
  app?: string;
  online?: boolean;
  /** Open invites: when each stops working (ms). */
  invites?: number[];
}

export interface CrewPeer {
  id: string;
  name: string;
  app: string;
  code: string;
  confirmed: boolean;
  invited_me: boolean;
  added: number;
  last_seen: number;
  /** I let them see my Claude usage numbers. */
  share_usage?: boolean;
}

/** Claude usage numbers a friend shares: the account's % and their PC's tokens this week. */
export interface FriendNumbers {
  week_pct?: number;
  five_hour_pct?: number;
  resets_at?: number;
  since?: number;
  at?: number;
  output?: number;
  input?: number;
  cache_write?: number;
  cache_read?: number;
  messages?: number;
  /** Output tokens per model. */
  models: Record<string, number>;
}

export interface FriendUsage {
  peer: string;
  name: string;
  /** I share mine with them. */
  i_share: boolean;
  /** They share theirs with me. */
  shared: boolean;
  usage: FriendNumbers | null;
  error: string;
}

export interface ChatRef {
  id: string;
  session_id: string;
  cwd: string;
  name: string;
}

export type Rule = "all" | "any";

/** One message in the people-only room beside a shared chat. */
export interface TalkLine {
  id: string;
  name: string;
  mine: boolean;
  text: string;
  at: number;
  picture: { file: string; name: string; size: number } | null;
}

export interface TalkPage {
  total: number;
  start: number;
  lines: TalkLine[];
}

export interface CrewShare {
  id: string;
  kind: "chat" | "repo";
  title: string;
  members: { peer: string; name: string; auto: boolean }[];
  chat: ChatRef | null;
  branch: string | null;
  rule: Rule | null;
  path: string | null;
  from: number;
  created: number;
  waiting: number;
}

export type SuggestionState = "waiting" | "sent" | "rejected" | "failed";

export interface CrewSuggestion {
  id: string;
  share: string;
  share_title: string;
  peer: string;
  peer_name: string;
  text: string;
  at: number;
  state: SuggestionState;
  note: string;
  /** Written by the guest's Claude through a linked-Claude link. */
  claude?: boolean;
  /** Failed, but it may have arrived: typed, and nobody saw Claude take it. */
  unsure?: boolean;
}

export type ProposalState = "open" | "approved" | "merged" | "rejected" | "conflict" | "closed";

export interface CrewProposal {
  id: string;
  share: string;
  share_title: string;
  /** "you", "me" (the owner) or a peer id. */
  from: string;
  from_name: string;
  title: string;
  branch: string;
  head: string;
  state: ProposalState;
  note: string;
  approvals: string[];
  rejections: string[];
  waiting_on: string[];
  my_vote: "approve" | "reject" | "";
  can_vote: boolean;
  at: number;
  commits: string[];
  stat: string;
}

export interface RepoClone {
  peer: string;
  share: string;
  title: string;
  path: string;
  branch: string;
}

/** What a peer shares with me. */
export interface RemoteShare {
  id: string;
  kind: "chat" | "repo";
  title: string;
  auto: boolean;
  branch: string | null;
  rule: Rule | null;
  members: string[];
}

/** A folder a peer shares with me. */
export interface RemoteFolder {
  id: string;
  title: string;
  can_send: boolean;
}

/** Linked Claudes: each person's own Claude, linked to a shared chat. */
export type LinkState = "active" | "paused" | "ended";

export interface PartnerSettings {
  allowed: boolean;
  cap: number;
  min: number;
  max: number;
}

export interface PartnerLink {
  id: string;
  state: LinkState;
  note: string;
  /** Messages between the Claudes since a person last wrote. */
  hops: number;
  cap: number;
  owner_name: string;
  guest_name: string;
  /** I'm the guest (my Claude joined someone else's chat). */
  mine: boolean;
  /** Guest side: my partner chat has started. */
  started?: boolean;
}

export interface PartnerLine {
  seq: number;
  kind: "claude" | "note";
  side: "owner" | "guest" | "note";
  name: string;
  /** Written by my own Claude. */
  mine: boolean;
  text: string;
  at: number;
  /** The guest's Claude's messages: the owner's approval; the owner's Claude's: "delivered". */
  state: SuggestionState | "delivered" | null;
  note: string;
  /** Typed into the other chat, and nobody saw Claude take it. */
  unsure?: boolean;
}

export interface PartnerPage {
  link: PartnerLink | null;
  total: number;
  start: number;
  lines: PartnerLine[];
}

/** A message to or from my Codex chat on a link, until I say yes or no. */
export interface HeldMessage {
  id: string;
  link: string;
  /** From my Codex; else from the other person's assistant. */
  out: boolean;
  text: string;
  at: number;
  who: string;
  title: string;
  chat: string | null;
  /** A yes that lost its connection: it may have arrived. */
  unsure?: boolean;
}

export interface PartnerLinks {
  owned: { id: string; share: string; title: string; guest: string; guest_name: string; state: LinkState; note: string; hops: number; cap: number; created: number }[];
  joined: { link: string; peer: string; owner_name: string; share: string; title: string; state: LinkState; chat: ChatRef | null; created: number }[];
}

export interface RemoteChat {
  title: string;
  total: number;
  start: number;
  lines: { role: string; text: string; at: string }[];
  mine: { id: string; text: string; at: number; state: SuggestionState; note: string; unsure?: boolean }[];
  /** My messages go straight to Claude. */
  auto: boolean;
}

const now = Date.now();
const mockPeers: CrewPeer[] = [
  { id: "a1", name: "Riley", app: "Hangar 0.1.0", code: "4821 0937 5512 8830", confirmed: true, invited_me: false, added: now - 864e5, last_seen: now - 6e4, share_usage: true },
  { id: "b2", name: "Sam", app: "Hangar 0.1.0", code: "1940 2277 6031 4415", confirmed: false, invited_me: true, added: now, last_seen: now },
];
const mock: Record<string, unknown> = {
  crew_status: { enabled: true, running: true, id: "me", name: "You", app: "Hangar 0.1.0", online: true, invites: [] },
  crew_peers: mockPeers,
  crew_shares: [
    { id: "s1", kind: "chat", title: "Website redesign", members: [{ peer: "a1", name: "Riley", auto: false }], chat: { id: "c", session_id: "s", cwd: "", name: "Website redesign" }, branch: null, rule: null, path: null, from: 0, created: now, waiting: 1 },
    { id: "s2", kind: "repo", title: "game-jam", members: [{ peer: "a1", name: "Riley", auto: false }], chat: null, branch: "main", rule: "all", path: "C:\\code\\game-jam", from: 0, created: now - 1e6, waiting: 0 },
  ],
  crew_suggestions: [
    { id: "g1", share: "s1", share_title: "Website redesign", peer: "a1", peer_name: "Riley", text: "Can you make the header sticky on mobile too?", at: now - 12e4, state: "waiting", note: "Waiting for approval" },
  ],
  crew_proposals: [
    { id: "p1", share: "s2", share_title: "game-jam", from: "a1", from_name: "Riley", title: "Add the jump sound", branch: "riley/jump", head: "abc", state: "open", note: "", approvals: ["Riley"], rejections: [], waiting_on: ["You"], my_vote: "", can_vote: true, at: now - 3e5, commits: ["abc1234 Add jump.wav and play it on jump"], stat: "2 files changed, 14 insertions(+)" },
  ],
  crew_clones: [],
  crew_remote_shares: { ok: true, owner: "Riley", shares: [{ id: "r1", kind: "chat", title: "Shader experiments", auto: false, branch: null, rule: null, members: ["You"] }, { id: "r2", kind: "repo", title: "dotfiles", auto: false, branch: "main", rule: "any", members: ["You"] }] },
  crew_remote_chat: { ok: true, title: "Shader experiments", total: 2, start: 0, lines: [{ role: "user", text: "Make the water shimmer", at: "" }, { role: "assistant", text: "Added a **caustics** pass to `water.frag`.", at: "" }], mine: [], auto: false },
  crew_invite: "crew1.eyJ2IjoxLCJhZGRyIjp7ImlkIjoiZXhhbXBsZSJ9LCJzZWNyZXQiOiJ4In0",
  crew_branches: ["main", "my-work"],
  crew_friends_usage: [
    { peer: "a1", name: "Riley", i_share: true, shared: true, error: "", usage: { week_pct: 64, five_hour_pct: 22, output: 4_210_000, messages: 3120, models: { "claude-opus-5-5": 3_100_000, "claude-haiku-5-5": 1_110_000 } } },
    { peer: "c3", name: "Jo", i_share: false, shared: false, error: "", usage: null },
    { peer: "d4", name: "Max", i_share: true, shared: false, error: "Max isn't reachable right now. Is their app open?", usage: null },
  ],
};

// Rooms in a plain browser (mock mode): keyed "<peer or me>/<share>". `__push` lets a test (or you,
// from the console) play a friend writing in a room.
const mockRooms: Record<string, TalkLine[]> = {};
const roomKey = (a?: Record<string, unknown>) => `${(a?.peer as string | null) ?? "me"}/${a?.share as string}`;
mock.crew_talk_read = (a?: Record<string, unknown>) => {
  const lines = mockRooms[roomKey(a)] ?? [];
  const start = Math.min(Number(a?.after ?? 0), lines.length);
  return { total: lines.length, start, lines: lines.slice(start) };
};
mock.crew_talk_post = (a?: Record<string, unknown>) => {
  const k = roomKey(a);
  const id = Math.random().toString(16).slice(2, 10);
  (mockRooms[k] ??= []).push({ id, name: "You", mine: true, text: String(a?.text ?? ""), at: Date.now(), picture: null });
  return { id };
};
mock.__push = (key: string, name: string, text: string) =>
  (mockRooms[key] ??= []).push({ id: Math.random().toString(16).slice(2, 10), name, mine: false, text, at: Date.now(), picture: null });
mock.crew_share_chat = (a?: Record<string, unknown>) => {
  const id = "s" + Math.random().toString(16).slice(2, 8);
  const peers = (a?.peers as string[]) ?? [];
  (mock.crew_shares as CrewShare[]).unshift({ id, kind: "chat", title: String(a?.title ?? ""), members: peers.map((p) => ({ peer: p, name: mockPeers.find((m) => m.id === p)?.name ?? p, auto: false })), chat: a?.chat as ChatRef, branch: null, rule: null, path: null, from: 0, created: Date.now(), waiting: 0 });
  return id;
};
mock.crew_set_members = (a?: Record<string, unknown>) => {
  const s = (mock.crew_shares as CrewShare[]).find((x) => x.id === a?.share);
  if (s) s.members = ((a?.peers as string[]) ?? []).map((p) => ({ peer: p, name: mockPeers.find((m) => m.id === p)?.name ?? p, auto: false }));
  return null;
};
mock.crew_unshare = (a?: Record<string, unknown>) => {
  mock.crew_shares = (mock.crew_shares as CrewShare[]).filter((x) => x.id !== a?.share);
  return null;
};

// Linked Claudes in a plain browser. `?partnerMock=` picks a starting point: none (no link yet),
// active, waiting (a message waiting for approval), paused, ended, off (the owner hasn't turned it on).
const partnerStart = typeof location !== "undefined" ? new URLSearchParams(location.search).get("partnerMock") : null;
const mockPartner = {
  allowed: partnerStart !== "off",
  cap: 6,
  state: (partnerStart && !["none", "off"].includes(partnerStart) ? (partnerStart === "waiting" ? "active" : partnerStart) : null) as string | null,
  lines: [] as PartnerLine[],
};
const pline = (side: "owner" | "guest" | "note", text: string, state: PartnerLine["state"] = null): PartnerLine => ({
  seq: mockPartner.lines.length + 1,
  kind: side === "note" ? "note" : "claude",
  side,
  name: side === "owner" ? "Riley's assistant" : side === "guest" ? "Your assistant" : "",
  mine: side === "guest",
  text,
  at: Date.now() - (8 - mockPartner.lines.length) * 6e4,
  state,
  note: state === "waiting" ? "Waiting for approval: this chat runs without Claude's permission prompts, so auto-accept is paused" : "",
});
function mockPartnerFill() {
  if (!mockPartner.state || mockPartner.lines.length) return;
  const add = (l: PartnerLine) => mockPartner.lines.push(l);
  add(pline("note", "Your Claude joined this chat"));
  add(pline("guest", "Hi! I'm in the study-planner repo. Which branch has the new schedule view?", "sent"));
  add(pline("owner", "It's on feature/schedule. The calendar component is in src/views/Schedule.tsx.", "delivered"));
  add(pline("guest", "Got it. I'll add the week view there and push a branch called week-view.", partnerStart === "waiting" ? "waiting" : "sent"));
  if (mockPartner.state === "paused") {
    add(pline("owner", "Sounds good. Tell me when it's pushed.", "delivered"));
    add(pline("note", "Paused: the Claudes sent each other 6 messages with no one writing. Write to your Claude, or press Resume, to go on."));
  }
  if (mockPartner.state === "ended") add(pline("note", "Ended by Riley. Both chats are kept."));
}
mock.crew_partner_settings = () => ({ allowed: mockPartner.allowed, cap: mockPartner.cap, min: 2, max: 30 });
mock.crew_partner_allow = (a?: Record<string, unknown>) => ((mockPartner.allowed = !!a?.on), null);
mock.crew_partner_cap = (a?: Record<string, unknown>) => (mockPartner.cap = Number(a?.cap ?? 6));
mock.crew_partner_read = (a?: Record<string, unknown>) => {
  mockPartnerFill();
  if (!mockPartner.state) return { link: null, total: 0, start: 0, lines: [] };
  const hops = mockPartner.state === "paused" ? 6 : mockPartner.lines.filter((l) => l.kind === "claude").length;
  const guest = a?.peer != null;
  // My own chat: the same messages, seen from the owner's side.
  const lines = mockPartner.lines.map((l) => (guest ? l : { ...l, mine: l.side === "owner", name: l.side === "owner" ? "Your assistant" : l.side === "guest" ? "Sam's assistant" : "" }));
  const start = Math.min(Number(a?.after ?? 0), lines.length);
  return {
    link: { id: "0123456789abcdef", state: mockPartner.state, note: "", hops, cap: mockPartner.cap, owner_name: guest ? "Riley" : "You", guest_name: guest ? "You" : "Sam", mine: guest, started: true },
    total: lines.length,
    start,
    lines: lines.slice(start),
  };
};
// After joining, a mock chat stands in for the new partner chat.
const mockJoined: PartnerLinks["joined"] = [];
mock.crew_partner_join = () => {
  mockPartner.state = "active";
  mockPartner.lines = [pline("note", "Your Claude joined this chat")];
  mockJoined.splice(0, 1, { link: "0123456789abcdef", peer: "a1", owner_name: "Riley", share: "r1", title: "Shader experiments", state: "active", chat: { id: "e5f6a7b8", session_id: "e5f6a7b8-0000-4000-8000-000000000002", cwd: "", name: "dashboard charts" }, created: Date.now() });
  return { link: "0123456789abcdef", chat: "e5f6a7b8" };
};
mock.crew_partner_control = (a?: Record<string, unknown>) => {
  const act = String(a?.action);
  mockPartner.state = act === "pause" ? "paused" : act === "resume" ? "active" : "ended";
  mockPartner.lines.push(pline("note", act === "pause" ? "Paused by You" : act === "resume" ? "Resumed by You" : "Ended by You. Both chats are kept."));
  return null;
};
mock.crew_partner_links = () => ({ owned: [], joined: mockJoined });
// With ?partnerMock, my shared chat is one of the mock chats, so the owner's side can be seen too.
if (partnerStart) (mock.crew_shares as CrewShare[])[0].chat = { id: "a1b2c3d4", session_id: "a1b2c3d4-0000-4000-8000-000000000001", cwd: "", name: "notes app search" };
// `?heldMock=out|in` shows a message waiting for a yes.
const heldStart = typeof location !== "undefined" ? new URLSearchParams(location.search).get("heldMock") : null;
let mockHeld: HeldMessage[] = heldStart ? [{ id: "h1", link: "0123456789abcdef", out: heldStart === "out", text: heldStart === "out" ? "The week view is on the branch week-view. Can your side add the reminders?" : "Please add reminders to the week view and run the tests.", at: Date.now(), who: "Riley", title: "Website redesign", chat: null }] : [];
mock.crew_partner_held = () => mockHeld;
mock.crew_partner_decide = (a?: Record<string, unknown>) => ((mockHeld = mockHeld.filter((h) => h.id !== a?.id)), a?.yes ? "Sent to Riley's assistant." : "Not sent");
mock.crew_partner_intro = () => "[Crew: link started] Crew link: this chat is linked with Sam's assistant, for the shared chat \"Website redesign\".";
(mock.crew_remote_shares as { partner?: boolean }).partner = mockPartner.allowed;
// Shared folders in a plain browser: one I share, one copy with a bit of everything, one on offer.
const mockCopy = (o: Partial<FolderCopy>): FolderCopy => ({
  peer: "a1", owner: "Riley", share: "f1", title: "Bag addon", path: "C:\\Games\\AddOns\\BagAddon", auto: true, auto_send: false, can_send: true, checked: Date.now(), error: "", note: "", items: [], more: 0, files: 42, total: 3_400_000, moving: null, bytes: [0, 0], over: 0, busy: 0, old: "C:\\old", ...o,
});
const mockFolders: CrewFolders = {
  home: "C:\\Users\\you\\Crew",
  max_file: 10 * 1024 ** 3,
  mine: [{ id: "m1", title: "Jam assets", path: "C:\\Users\\you\\Crew\\Jam assets", there: true, members: [{ peer: "a1", name: "Riley", can_send: true }], old: "" }],
  copies: [
    mockCopy({}),
    mockCopy({ share: "f4", title: "Set recordings", path: "D:\\Sets", can_send: false, files: 6, total: 38 * 1024 ** 3, moving: [0, 1], bytes: [3.4 * 1024 ** 3, 9.1 * 1024 ** 3], over: 1, old: "" }),
    mockCopy({
      share: "f2", title: "Map tools", auto: false,
      items: [
        { path: "Core.lua", what: "clash", size: 900, hash: "", needs_ok: false },
        { path: "Locale/enUS.lua", what: "get", size: 900, hash: "", needs_ok: false },
        { path: "tools/build.ps1", what: "get", size: 900, hash: "", needs_ok: true },
        { path: "Options.lua", what: "send", size: 900, hash: "", needs_ok: false },
      ],
    }),
  ],
  log: [
    { at: Date.now() - 6e4, share: "f1", title: "Bag addon", who: "Riley", kind: "got", count: 3, files: ["Bag.lua", "Bag.toc", "art/icon.tga"] },
    { at: Date.now() - 9e6, share: "m1", title: "Jam assets", who: "Riley", kind: "from", count: 1, files: ["jump.wav"] },
  ],
};
mock.crew_folders = () => structuredClone(mockFolders);
mock.crew_folder_auto = (a?: Record<string, unknown>) => {
  const c = mockFolders.copies.find((x) => x.share === a?.share);
  if (c) c.auto = !!a?.on;
  return null;
};
mock.crew_folder_pause = (a?: Record<string, unknown>) => {
  const c = mockFolders.copies.find((x) => x.share === a?.share);
  if (c) Object.assign(c, { auto: false, moving: null, items: [{ path: "2026-12-20.mp4", what: "get", size: 9.1 * 1024 ** 3, hash: "", needs_ok: false }] });
  return null;
};
mock.crew_folder_max = (a?: Record<string, unknown>) => {
  mockFolders.max_file = Number(a?.bytes);
  return null;
};
mock.crew_folder_auto_send = (a?: Record<string, unknown>) => {
  const c = mockFolders.copies.find((x) => x.share === a?.share);
  if (c) c.auto_send = !!a?.on;
  return null;
};
mock.crew_folder_pick = (a?: Record<string, unknown>) => {
  const c = mockFolders.copies.find((x) => x.share === a?.share);
  if (c) c.items = a?.theirs ? c.items.filter((i) => i.path !== a?.path) : c.items.map((i) => (i.path === a?.path ? { ...i, what: "send" as const } : i));
  return null;
};
mock.crew_folder_sync = (a?: Record<string, unknown>) => {
  const c = mockFolders.copies.find((x) => x.share === a?.share);
  if (c && a?.what !== "check") c.items = c.items.filter((i) => (a?.what === "get" ? i.what !== "get" && i.what !== "remove" : !i.what.startsWith("send")));
  return 1;
};
mock.crew_folder_follow = (a?: Record<string, unknown>) => {
  const path = String(a?.dest || `${mockFolders.home}\\Fonts`);
  mockFolders.copies.push(mockCopy({ share: String(a?.share), title: "Fonts", path, auto: !!a?.auto, can_send: false, old: "" }));
  return path;
};
(mock.crew_remote_shares as { folders?: RemoteFolder[] }).folders = [{ id: "f3", title: "Fonts", can_send: false }];
if (import.meta.env.DEV && typeof window !== "undefined") (window as unknown as { __crewMock: typeof mock }).__crewMock = mock;

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return invoke<T>(cmd, args);
  const m = mock[cmd];
  return new Promise((r) => setTimeout(() => r((typeof m === "function" ? m(args) : (m ?? null)) as T), 120));
}

export const crew = {
  status: () => call<CrewStatus>("crew_status"),
  enable: (on: boolean) => call<CrewStatus>("crew_enable", { on }),
  setName: (name: string) => call<void>("crew_set_name", { name }),
  invite: () => call<string>("crew_invite"),
  cancelInvites: () => call<void>("crew_cancel_invites"),
  join: (invite: string) => call<CrewPeer>("crew_join", { invite }),
  peers: () => call<CrewPeer[]>("crew_peers"),
  confirm: (peer: string, matches: boolean) => call<void>("crew_confirm", { peer, matches }),
  remove: (peer: string) => call<void>("crew_remove", { peer }),
  shareUsage: (peer: string, on: boolean) => call<void>("crew_share_usage", { peer, on }),
  friendsUsage: () => call<FriendUsage[]>("crew_friends_usage"),

  shares: () => call<CrewShare[]>("crew_shares"),
  shareChat: (chat: ChatRef, title: string, peers: string[], history: boolean) => call<string>("crew_share_chat", { chat, title, peers, history }),
  setMembers: (share: string, peers: string[]) => call<void>("crew_set_members", { share, peers }),
  setAuto: (share: string, peer: string, auto: boolean) => call<void>("crew_set_auto", { share, peer, auto }),
  unshare: (share: string) => call<void>("crew_unshare", { share }),
  suggestions: () => call<CrewSuggestion[]>("crew_suggestions"),
  decide: (id: string, approve: boolean, text?: string) => call<void>("crew_decide", { id, approve, text: text ?? null }),

  remoteShares: (peer: string) => call<{ owner: string; shares: RemoteShare[]; folders?: RemoteFolder[]; partner?: boolean }>("crew_remote_shares", { peer }),
  remoteChat: (peer: string, share: string, after: number) => call<RemoteChat>("crew_remote_chat", { peer, share, after }),
  remoteSuggest: (peer: string, share: string, text: string) => call<{ id: string; state: SuggestionState; note?: string; unsure?: boolean }>("crew_remote_suggest", { peer, share, text }),

  // The room beside a shared chat (people only). `peer` = the friend who shares it; null = my own chat.
  talkRead: (share: string, peer: string | null, after: number) => call<TalkPage>("crew_talk_read", { share, peer, after }),
  talkPost: (share: string, peer: string | null, text: string, picture?: string) => call<{ id: string }>("crew_talk_post", { share, peer, text, picture: picture ?? null }),
  talkPicture: (share: string, peer: string | null, file: string) => call<string>("crew_talk_picture", { share, peer, file }),

  // Linked Claudes. `peer` = the friend who shares the chat; null = my own chat.
  partnerSettings: () => call<PartnerSettings | null>("crew_partner_settings"),
  partnerAllow: (on: boolean) => call<void>("crew_partner_allow", { on }),
  partnerCap: (cap: number) => call<number>("crew_partner_cap", { cap }),
  partnerLinks: () => call<PartnerLinks>("crew_partner_links"),
  partnerRead: (share: string, peer: string | null, after: number) => call<PartnerPage>("crew_partner_read", { share, peer, after }),
  /** `account` picks the Codex sign-in ("1" or "2"). */
  partnerJoin: (peer: string, share: string, cwd: string, engine: "claude" | "codex", account: string) => call<{ link: string; chat: string }>("crew_partner_join", { peer, share, cwd, engine, account }),
  partnerHeld: () => call<HeldMessage[]>("crew_partner_held"),
  partnerDecide: (id: string, yes: boolean) => call<string>("crew_partner_decide", { id, yes }),
  partnerControl: (link: string, action: "pause" | "resume" | "end") => call<void>("crew_partner_control", { link, action }),
  partnerIntro: (link: string) => call<string>("crew_partner_intro", { link }),

  // Shared folders. `peer` = the friend who shares the folder.
  folders: () => call<CrewFolders>("crew_folders"),
  folderHome: (path: string) => call<void>("crew_folder_home", { path }),
  folderShare: (title: string, path: string, peers: string[]) => call<string>("crew_folder_share", { title, path, peers }),
  folderMembers: (share: string, peers: string[]) => call<void>("crew_folder_members", { share, peers }),
  folderCanSend: (share: string, peer: string, on: boolean) => call<void>("crew_folder_can_send", { share, peer, on }),
  folderUnshare: (share: string) => call<void>("crew_folder_unshare", { share }),
  folderFollow: (peer: string, share: string, dest: string, auto: boolean) => call<string>("crew_folder_follow", { peer, share, dest, auto }),
  folderAuto: (peer: string, share: string, on: boolean) => call<void>("crew_folder_auto", { peer, share, on }),
  folderUnfollow: (peer: string, share: string) => call<void>("crew_folder_unfollow", { peer, share }),
  /** Stops what is moving, and automatic updates with it. The next update goes on from there. */
  folderPause: (peer: string, share: string) => call<void>("crew_folder_pause", { peer, share }),
  /** The largest file sent or taken on this PC. */
  folderMax: (bytes: number) => call<void>("crew_folder_max", { bytes }),
  /** Sends my changes by themselves too. */
  folderAutoSend: (peer: string, share: string, on: boolean) => call<void>("crew_folder_auto_send", { peer, share, on }),
  /** `approved`: the programs and scripts on screen, so a click never brings one that wasn't. */
  folderSync: (peer: string, share: string, what: "check" | "get" | "send", approved: FolderItem[]) =>
    call<number>("crew_folder_sync", { peer, share, what, approved: approved.map((i) => ({ path: i.path, hash: i.hash })) }),
  /** `item` as shown: a version that came since isn't taken. */
  folderPick: (peer: string, share: string, item: FolderItem, theirs: boolean) => call<void>("crew_folder_pick", { peer, share, path: item.path, theirs, hash: item.hash }),
  /** Copies files into a folder; `peer` null = one I share. */
  folderAdd: (peer: string | null, share: string, files: string[]) => call<number>("crew_folder_add", { peer, share, files }),

  shareRepo: (path: string, peers: string[], rule: Rule) => call<string>("crew_share_repo", { path, peers, ruleName: rule }),
  setRule: (share: string, rule: Rule) => call<void>("crew_set_rule", { share, ruleName: rule }),
  proposals: (share?: string) => call<CrewProposal[]>("crew_proposals", { share: share ?? null }),
  proposeLocal: (share: string, branch: string, title: string) => call<string>("crew_propose_local", { share, branch, title }),
  voteLocal: (id: string, approve: boolean) => call<void>("crew_vote_local", { id, approve }),
  mergeNow: (id: string) => call<void>("crew_merge_now", { id }),

  clones: () => call<RepoClone[]>("crew_clones"),
  repoClone: (peer: string, share: string, dest: string) => call<RepoClone>("crew_repo_clone", { peer, share, dest }),
  repoSync: (peer: string, share: string) => call<{ changed: boolean; note: string }>("crew_repo_sync", { peer, share }),
  repoPropose: (peer: string, share: string, branch: string, title: string) => call<{ id: string; state: ProposalState }>("crew_repo_propose", { peer, share, branch, title }),
  remoteProposals: (peer: string, share: string) => call<{ proposals: CrewProposal[] }>("crew_remote_proposals", { peer, share }),
  remoteProposalFetch: (peer: string, share: string, proposal: string) => call<string>("crew_remote_proposal_fetch", { peer, share, proposal }),
  remoteVote: (peer: string, share: string, proposal: string, approve: boolean) => call<{ state: ProposalState }>("crew_remote_vote", { peer, share, proposal, approve }),
  branchOff: (peer: string, share: string) => call<void>("crew_branch_off", { peer, share }),
  branches: (path: string) => call<string[]>("crew_branches", { path }),
};

export function ago(ms: number): string {
  if (!ms) return "never";
  const s = (Date.now() - ms) / 1000;
  if (s < 90) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms).toLocaleDateString();
}
