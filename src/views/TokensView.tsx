import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import clsx from "clsx";
import { RefreshCw, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { tokens as short } from "../components/UsagePanel";
import { errText, inTauri } from "../lib/api";
import { useStore } from "../lib/store";
import { DAYS, chatName, chatRows, dayRows, dayStarts, groupOf, none, plus, projectRows, roundUp, used, type ChatUse, type Day, type TokenUse, type Tokens } from "../lib/tokenUse";

// Where the tokens went: per day, per project and per chat, Claude and Codex together. Rust counts
// them from the logs on this PC (tokens.rs).

// Checked for color blindness and contrast on every palette's panel color.
const CLAUDE = "#c08418";
const CODEX = "#3987e5";
const SPANS = [1, 7, 30];
const PAGE = 20;

const full = (n: number) => Math.round(n).toLocaleString("en-US");
const dayName = (t: number) => new Date(t).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" });
const ago = (t: number) => new Date(t).toLocaleDateString("en-US", { month: "short", day: "numeric" });

function mockUse(): TokenUse {
  const names = ["Shop coupons", "Fix the login page", "Holiday photos page", "Backup script", "", "Invoice totals", "Map tiles", "Newsletter"];
  const projects = ["Web shop", "Web shop", "Photo site", "", "", "Invoices", "Trail map", "Newsletter"];
  const chats = Array.from({ length: 46 }, (_, i): ChatUse => {
    const days: Record<string, Tokens> = {};
    for (let d = DAYS - 1 - (i % 9); d >= 0; d -= 1 + (i % 4)) {
      const n = 40_000 + ((i * 7919 + d * 104_729) % 900_000) / (1 + (i % 7));
      days[d] = { fresh: Math.round(n), output: Math.round(n / 9), reread: Math.round(n * 24) };
    }
    const k = i % names.length;
    return { id: i % 5 === 4 ? "" : `s${i}`, done: i % 5 === 4, session: `s${i}`, codex: i % 3 === 2, name: names[k] && `${names[k]}${i >= names.length ? ` ${1 + Math.floor(i / names.length)}` : ""}`, cwd: `C:\\work\\${k === 3 ? "scripts" : "site"}`, project: projects[k], last: Date.now() - i * 3_600_000, days };
  });
  return { at: Date.now(), chats };
}

const fetchUse = (days: number[]): Promise<TokenUse> => (inTauri ? invoke<TokenUse>("token_use", { days }) : new Promise((r) => setTimeout(() => r(mockUse()), 300)));

/** The last count, so coming back to the page shows something right away. */
let kept: { use: TokenUse; starts: number[] } | null = null;

const Dot = ({ color }: { color: string }) => <span className="inline-block w-2.5 h-2.5 rounded-[3px] shrink-0" style={{ background: color }} />;

/** One bar, split into Claude and Codex, as long as its share of the biggest one. */
function Bar({ claude, codex, max }: { claude: number; codex: number; max: number }) {
  const part = (n: number, color: string) => n > 0 && <span className="h-full min-w-[2px] last:rounded-r" style={{ flexGrow: n, flexBasis: 0, background: color }} />;
  return (
    <span className="block h-1.5 w-full" aria-hidden="true">
      <span className="flex gap-[2px] h-full" style={{ width: `${Math.max(0.6, ((claude + codex) / (max || 1)) * 100)}%` }}>
        {part(claude, CLAUDE)}
        {part(codex, CODEX)}
      </span>
    </span>
  );
}

function DayChart({ days }: { days: Day[] }) {
  const [at, setAt] = useState<number | null>(null);
  const top = roundUp(Math.max(...days.map((d) => used(d.claude) + used(d.codex))));
  const every = Math.ceil(days.length / 8);
  const d = at === null ? undefined : days[at];
  return (
    <div className="relative pl-12" onMouseLeave={() => setAt(null)}>
      <div className="relative h-44">
        {[1, 0.5, 0].map((f) => (
          <div key={f} className="absolute inset-x-0 border-t border-line/60" style={{ bottom: `${f * 100}%` }}>
            <span className="absolute -left-12 w-10 -top-2 text-right text-[11px] text-faint num">{f ? short(top * f) : "0"}</span>
          </div>
        ))}
        <div className="absolute inset-0 flex gap-[2px]">
          {days.map((x, i) => {
            const [a, b] = [used(x.claude), used(x.codex)];
            const label = `${dayName(x.start)}: Claude ${full(a)}, Codex ${full(b)} new tokens`;
            return (
              <button key={x.start} aria-label={label} onMouseEnter={() => setAt(i)} onFocus={() => setAt(i)} onBlur={() => setAt(null)} className={clsx("flex-1 min-w-0 h-full flex flex-col justify-end items-center gap-[2px] cursor-default rounded-t", at === i && "bg-raise/60")}>
                {b > 0 && <span className="w-full max-w-7 rounded-t min-h-[2px]" style={{ height: `${(b / top) * 100}%`, background: CODEX }} />}
                {a > 0 && <span className={clsx("w-full max-w-7 min-h-[2px]", !b && "rounded-t")} style={{ height: `${(a / top) * 100}%`, background: CLAUDE }} />}
              </button>
            );
          })}
        </div>
        {d && at !== null && (
          <div className="absolute z-10 top-1 pointer-events-none rounded-lg border border-line bg-night px-3 py-2 text-[12px] whitespace-nowrap shadow-lg" style={at < days.length / 2 ? { left: `calc(${((at + 1) / days.length) * 100}% + 8px)` } : { right: `calc(${(1 - at / days.length) * 100}% + 8px)` }}>
            <div className="font-medium mb-1">{dayName(d.start)}</div>
            {([["Codex", CODEX, d.codex], ["Claude", CLAUDE, d.claude]] as const).map(([n, color, t]) => (
              <div key={n} className="flex items-center gap-2">
                <Dot color={color} /> <span className="text-dim flex-1">{n}</span> <span className="num">{short(used(t))} new</span> <span className="num text-faint">{short(t.reread)} re-read</span>
              </div>
            ))}
          </div>
        )}
      </div>
      <div className="flex gap-[2px] mt-1.5 h-4">
        {days.map((x, i) => (
          <span key={x.start} className="flex-1 min-w-0 relative">
            {(days.length - 1 - i) % every === 0 && <span className="absolute left-1/2 -translate-x-1/2 text-[11px] text-faint whitespace-nowrap">{ago(x.start)}</span>}
          </span>
        ))}
      </div>
    </div>
  );
}

function DayTable({ days }: { days: Day[] }) {
  return (
    <div className="max-h-56 overflow-y-auto">
      <table className="w-full text-[12.5px] num selectable">
        <thead className="text-faint text-left sticky top-0 bg-panel">
          <tr>
            {["Day", "Claude, new", "Claude, re-read", "Codex, new", "Codex, re-read"].map((h, i) => (
              <th key={h} className={clsx("font-normal py-1", i && "text-right")}>{h}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {[...days].reverse().map((d) => (
            <tr key={d.start} className="border-t border-line/50">
              <td className="py-1">{dayName(d.start)}</td>
              {[used(d.claude), d.claude.reread, used(d.codex), d.codex.reread].map((n, i) => (
                <td key={i} className="text-right">{full(n)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

const split = (t: Tokens) => `${full(t.fresh)} new input, ${full(t.output)} written, ${full(t.reread)} re-read`;

function More({ shown, all, more }: { shown: number; all: number; more: () => void }) {
  if (shown >= all) return null;
  return (
    <button onClick={more} className="mt-1 h-8 px-2 text-[12.5px] text-gold hover:underline underline-offset-2">
      Show more ({all - shown} left)
    </button>
  );
}

export function TokensView() {
  const set = useStore((s) => s.set);
  const [data, setData] = useState(kept);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [progress, setProgress] = useState<[number, number] | null>(null);
  const [span, setSpan] = useState(7);
  const [table, setTable] = useState(false);
  const [project, setProject] = useState<string | null>(null);
  const [shown, setShown] = useState({ projects: PAGE, chats: PAGE });
  const alive = useRef(true);

  const load = async () => {
    setBusy(true);
    setErr("");
    const starts = dayStarts(Date.now());
    try {
      kept = { use: await fetchUse(starts), starts };
      if (alive.current) setData(kept);
    } catch (e) {
      if (alive.current) setErr(errText(e));
    } finally {
      if (alive.current) {
        setBusy(false);
        setProgress(null);
      }
    }
  };

  useEffect(() => {
    alive.current = true;
    const un = inTauri ? listen<[number, number]>("hangar://tokens", (e) => alive.current && setProgress(e.payload)) : Promise.resolve(() => {});
    void load();
    return () => {
      alive.current = false;
      void un.then((f) => f());
    };
  }, []);

  const from = DAYS - span;
  const rows = useMemo(() => chatRows(data?.use.chats ?? [], from), [data, from]);
  const projects = useMemo(() => projectRows(rows), [rows]);
  const picked = projects.find((p) => p.item.key === project);
  const chats = picked ? rows.filter((r) => groupOf(r.item).key === project) : rows;
  // The chart always shows at least a week: one bar says nothing.
  const days = useMemo(() => {
    const shownIn = (data?.use.chats ?? []).filter((c) => !picked || groupOf(c).key === picked.item.key);
    return dayRows(shownIn, data?.starts ?? [], Math.min(from, DAYS - 7));
  }, [data, from, picked]);
  const sum = chats.reduce((a, r) => ({ all: plus(a.all, r.tokens), claude: a.claude + r.claude, codex: a.codex + r.codex }), { all: none(), claude: 0, codex: 0 });
  const total = used(sum.all);
  const pct = (n: number) => (total ? `${Math.round((n / total) * 100)}%` : "0%");

  const open = (c: ChatUse) =>
    set({ view: { type: "chats" }, chatFocus: c.codex ? { id: c.id, session_id: c.id, name: c.name } : { id: c.session.slice(0, 8), session_id: c.session, name: c.name || undefined, cwd: c.cwd } });

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[1180px] mx-auto px-8 py-7">
        <header className="flex flex-wrap items-center gap-3 mb-1">
          <h1 className="text-[22px] font-semibold flex-1">Tokens</h1>
          <div className="flex rounded-lg border border-line p-0.5" role="group" aria-label="How far back">
            {SPANS.map((n) => (
              <button key={n} aria-pressed={span === n} onClick={() => setSpan(n)} className={clsx("h-7 px-3 rounded-md text-[12.5px]", span === n ? "bg-raise text-moon" : "text-dim hover:text-moon")}>
                {n === 1 ? "Today" : `${n} days`}
              </button>
            ))}
          </div>
          <button title="Count again" disabled={busy} onClick={() => void load()} className="w-8 h-8 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise disabled:opacity-40">
            <RefreshCw size={15} className={busy ? "animate-spin" : undefined} />
          </button>
        </header>
        <p className="text-dim text-[13.5px] mb-5 max-w-[75ch]">
          What your Claude and Codex chats on this PC used. New tokens are what you and the chat added; re-read ones are the chat so far, sent along again with every message. Long chats re-read the most.
        </p>

        {err && <p className="mb-4 rounded-xl border border-bad/40 bg-bad/10 p-3 text-[13px] selectable">The count didn't finish. {err}</p>}
        {!data && !err && (
          <div className="rounded-xl border border-line bg-panel/50 p-6 text-dim" role="status">
            <p>{progress ? `Reading your chats' logs: ${full(progress[0])} of ${full(progress[1])}` : "Reading your chats' logs…"}</p>
            <p className="text-[12.5px] text-faint mt-1">The first time can take a few minutes. After that only what's new is read.</p>
            {progress && (
              <div className="mt-3 h-1.5 rounded-full bg-raise overflow-hidden">
                <div className="h-full bg-gold" style={{ width: `${(progress[0] / Math.max(1, progress[1])) * 100}%` }} />
              </div>
            )}
          </div>
        )}

        {data && (
          <>
            <section className="rounded-xl border border-line bg-panel/50 p-5">
              <div className="flex flex-wrap items-end gap-x-8 gap-y-2 mb-5">
                <div>
                  <div className="text-[12.5px] text-dim flex items-center gap-2">
                    {picked ? picked.item.name : "All projects"}, {span === 1 ? "today" : `last ${span} days`}
                    {picked && (
                      <button onClick={() => setProject(null)} className="inline-flex items-center gap-1 text-gold hover:underline underline-offset-2">
                        <X size={12} /> show all
                      </button>
                    )}
                  </div>
                  <div className="text-[30px] leading-tight font-semibold num" title={split(sum.all)}>
                    {short(total)} <span className="text-[14px] font-normal text-dim">new tokens</span>
                  </div>
                </div>
                {([["Claude", CLAUDE, sum.claude], ["Codex", CODEX, sum.codex]] as const).map(([n, color, v]) => (
                  <div key={n} className="text-[13px] pb-1">
                    <span className="flex items-center gap-1.5 text-dim">
                      <Dot color={color} /> {n}
                    </span>
                    <span className="num">{short(v)}</span> <span className="text-faint num">{pct(v)}</span>
                  </div>
                ))}
                <div className="text-[13px] pb-1">
                  <span className="block text-dim">Re-read</span>
                  <span className="num">{short(sum.all.reread)}</span>
                </div>
                <button onClick={() => setTable((t) => !t)} className="ml-auto h-7 px-2 text-[12.5px] text-dim hover:text-moon">
                  {table ? "Show as chart" : "Show as table"}
                </button>
              </div>
              {table ? <DayTable days={days} /> : <DayChart days={days} />}
            </section>

            <div className="grid gap-5 mt-5 lg:grid-cols-2">
              <section className="rounded-xl border border-line bg-panel/50 p-5 min-w-0">
                <h2 className="font-medium">By project</h2>
                <p className="text-[12.5px] text-faint mb-2">Click one to see only its chats.</p>
                {projects.slice(0, shown.projects).map((p) => (
                  <button
                    key={p.item.key}
                    aria-pressed={project === p.item.key}
                    onClick={() => {
                      setProject(project === p.item.key ? null : p.item.key);
                      setShown((s) => ({ ...s, chats: PAGE }));
                    }}
                    title={split(p.tokens)}
                    className={clsx("block w-[calc(100%+16px)] text-left rounded-lg px-2 -mx-2 py-1.5", project === p.item.key ? "bg-raise" : "hover:bg-raise/50")}
                  >
                    <span className="flex items-baseline gap-2 text-[13.5px]">
                      <span className="truncate">{p.item.name}</span>
                      <span className="text-[12px] text-faint whitespace-nowrap flex-1">
                        {p.item.folder && "folder, "}
                        {p.chats} {p.chats === 1 ? "chat" : "chats"}
                      </span>
                      <span className="num">{short(used(p.tokens))}</span>
                    </span>
                    <span className="block mt-1">
                      <Bar claude={p.claude} codex={p.codex} max={used(projects[0].tokens)} />
                    </span>
                  </button>
                ))}
                {!projects.length && <p className="text-dim text-[13px] py-3">No chats used tokens in this time.</p>}
                <More shown={shown.projects} all={projects.length} more={() => setShown((s) => ({ ...s, projects: s.projects + PAGE }))} />
              </section>

              <section className="rounded-xl border border-line bg-panel/50 p-5 min-w-0">
                <h2 className="font-medium">{picked ? `Chats in ${picked.item.name}` : "By chat"}</h2>
                <p className="text-[12.5px] text-faint mb-2">Helpers a chat started count as that chat.</p>
                {chats.slice(0, shown.chats).map((r) => {
                  const c = r.item;
                  const inside = (
                    <>
                      <span className="flex items-baseline gap-2 text-[13.5px]">
                        <span className={clsx("truncate", !c.name && "text-dim")}>{chatName(c)}</span>
                        <span className="text-[12px] text-faint truncate flex-1 min-w-12">
                          {c.codex ? "Codex" : "Claude"}
                          {!picked && c.project && `, ${c.project}`}, {ago(c.last)}
                          {c.done && ", finished"}
                        </span>
                        <span className="num">{short(used(r.tokens))}</span>
                      </span>
                      <span className="block mt-1">
                        <Bar claude={r.claude} codex={r.codex} max={used(chats[0].tokens)} />
                      </span>
                    </>
                  );
                  const cls = "block w-[calc(100%+16px)] text-left rounded-lg px-2 -mx-2 py-1.5";
                  return c.id ? (
                    <button key={c.session} title={`${split(r.tokens)}\nClick to open it in Chats`} onClick={() => open(c)} className={clsx(cls, "hover:bg-raise/50")}>
                      {inside}
                    </button>
                  ) : (
                    <div key={c.session} title={`${split(r.tokens)}\n${c.done ? "Finished" : "Started outside Hangar"}`} className={cls}>
                      {inside}
                    </div>
                  );
                })}
                <More shown={shown.chats} all={chats.length} more={() => setShown((s) => ({ ...s, chats: s.chats + PAGE }))} />
              </section>
            </div>
            <p className="mt-4 text-[12px] text-faint">
              Counted {new Date(data.use.at).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" })} from the logs Claude Code and Codex keep on this PC. Not counted: Codex chats closed with their log recycled, the phone and desktop apps, claude.ai, ChatGPT, and other computers.
            </p>
          </>
        )}
      </div>
    </div>
  );
}
