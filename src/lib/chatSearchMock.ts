// A made-up answer from the chat search, for previewing it in a plain browser.
import { mockConversation } from "./chatMocks";
import { searchWords, type SaidAt, type SearchChat, type SearchFound, type Who } from "./chatSearchCore";

type Said = Omit<SaidAt, "n">;
const turns = (day: string, ...texts: string[]): Said[] => texts.map((text, i) => ({ role: i % 2 ? "assistant" : "user", at: `${day}T10:0${i}:00.000Z`, text }));

const DUET_ONE = "This suits Duet:\n\n```duet\ntitle: Compare trains to the coast\nwhy: several sites to look through\n\nFind trains for a weekend in May, with price and travel time.\n```";
const DUET_TWO = "Two more:\n\n```duet\ntitle: Quiet places to stay\nwhy: reading reviews takes a while\n\nFind three quiet guest houses near the beach.\n```\n\n```duet\ntitle: Draft a question about bikes\n\nWrite an email asking whether the train takes bikes.\n```";

function chats(): { chat: Omit<SearchChat, "hits" | "total" | "last_at">; said: Said[] }[] {
  const chat = (key: string, title: string, more: Partial<SearchChat>) => ({ key, session_id: key, title, cwd: "D:\\Projects\\garden", engine: "claude" as const, place: "open" as const, ...more });
  const listed = "a1b2c3d4-0000-4000-8000-000000000001";
  return [
    // The same chat as the first one in the preview's list, so this one opens.
    { chat: chat(listed, "notes app search", {}), said: mockConversation(listed, Infinity).messages.flatMap((m) => (m.role === "tool" ? [] : [{ role: m.role, at: m.at, text: m.text }])) },
    { chat: chat("terminal", "garden planner list", {}), said: turns("2025-11-03", "Can the plant list get a search too?", "Yes. It filters by name and by month.") },
    { chat: chat("codex-other", "Lights for the garden", { engine: "codex", place: "other" }), said: turns("2026-01-02", "Where should the lantern go?", "By the pond: the list of paths shows both pass it.", "And in winter?", "Keep it there; it is dark by five.") },
    { chat: chat("archived", "seed list", { place: "archived" }), said: turns("2025-12-20", "Make a list of seeds to order.", "Here is the list: peas, kale and marigolds.") },
    { chat: chat("duet", "trip to the coast", { cwd: "D:\\Projects\\trip" }), said: turns("2026-01-02", "Find me a way to get there.", DUET_ONE, "And somewhere to stay?", DUET_TWO) },
    { chat: chat("note:1", "old build cleanup", { place: "note" }), said: [{ role: "note", at: "", text: "- Asked for a list of old builds\n- 14 folders went to the Recycle Bin\n- Nothing left open" }] },
  ];
}

export function mockSearch(query: string, who: Who): SearchFound {
  const words = searchWords(query);
  const all = chats();
  const found = all.flatMap(({ chat, said }): SearchChat[] => {
    const hits = said
      .map((s, n) => ({ n, role: s.role, at: s.at, snippet: s.text.replace(/\s+/g, " ").slice(0, 260), text: s.text.toLowerCase() }))
      .filter((s) => words.length && words.every((w) => s.text.includes(w)))
      .filter((s) => !who || (who === "you" ? s.role === "user" : s.role === "assistant" && chat.engine === who))
      .map(({ text: _, ...hit }) => hit)
      .reverse();
    return hits.length ? [{ ...chat, hits: hits.slice(0, 40), total: hits.length, last_at: hits[0].at || "2025-10-01T12:00:00Z" }] : [];
  });
  return { chats: found.sort((a, b) => b.last_at.localeCompare(a.last_at)), searched: all.length, messages: all.reduce((n, c) => n + c.said.length, 0) };
}

export function mockSaid(key: string, n: number, before: number, after: number): SaidAt[] {
  const said = chats().find((c) => c.chat.key === key)?.said ?? [];
  return said.map((s, i) => ({ ...s, n: i })).slice(Math.max(0, n - before), n + after + 1);
}

export function mockDuetChats(): SearchChat[] {
  return chats().flatMap(({ chat, said }) => {
    const hits = said.map((s, n) => ({ n, role: s.role, at: s.at, snippet: s.text })).filter((h) => h.role === "assistant" && h.snippet.includes("```duet"));
    return hits.length ? [{ ...chat, hits, total: hits.length, last_at: hits[0].at }] : [];
  });
}

export function mockCodexApp(): SearchChat[] {
  return chats().flatMap(({ chat, said }) => (chat.place === "other" ? [{ ...chat, hits: [], total: said.length, last_at: said[said.length - 1].at }] : []));
}
