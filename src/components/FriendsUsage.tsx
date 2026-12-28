import { useEffect, useState } from "react";
import { crew, type FriendNumbers, type FriendUsage } from "../lib/crew";
import { useStore } from "../lib/store";

/** "claude-opus-5-5" -> "Opus 5.5". */
function modelName(id: string): string {
  const m = id.match(/^claude-([a-z]+)-(\d+)-(\d+)/i);
  return m ? `${m[1][0].toUpperCase()}${m[1].slice(1)} ${m[2]}.${m[3]}` : id;
}

function short(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(Math.round(n));
}

function topModel(u: FriendNumbers): string {
  const best = Object.entries(u.models ?? {}).sort((a, b) => b[1] - a[1])[0];
  return best ? modelName(best[0]) : "";
}

interface Row {
  key: string;
  name: string;
  me: boolean;
  u: FriendNumbers | null;
  note: string;
}

/**
 * You and your Crew friends side by side: each one's weekly % of their own Claude plan and the
 * output tokens their PC used this week. Friends appear once they turn on "Share usage" for you
 * in their Crew page; you choose the same for each of them in yours.
 */
export function FriendsUsage({ mine }: { mine: FriendNumbers | null }) {
  const go = useStore((s) => s.go);
  const [rows, setRows] = useState<FriendUsage[] | null>(null);
  const [err, setErr] = useState("");
  const [sort, setSort] = useState<"output" | "week_pct">("output");
  const now = Date.now() / 1000;

  useEffect(() => {
    let live = true;
    crew
      .friendsUsage()
      .then((r) => live && setRows(r ?? []))
      .catch((e) => live && setErr(String(e)));
    return () => {
      live = false;
    };
  }, []);

  const all: Row[] = [
    { key: "me", name: "You", me: true, u: mine, note: "" },
    ...(rows ?? []).map((f) => ({
      key: f.peer,
      name: f.name,
      me: false,
      u: f.shared && f.usage
        ? f.usage.resets_at && f.usage.resets_at <= now ? { ...f.usage, week_pct: undefined } : f.usage
        : null,
      note: f.error || (f.shared ? "" : "Hasn't shared their usage with you"),
    })),
  ].sort((a, b) => (b.u?.[sort] ?? -1) - (a.u?.[sort] ?? -1));
  const maxOut = Math.max(1, ...all.map((r) => r.u?.output ?? 0));

  return (
    <div className="border-t border-line pt-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium">You and your friends</span>
        {!!rows?.length && (
          <select aria-label="Rank Claude devices by" value={sort} className="ml-auto text-xs rounded-md border border-line bg-night px-2 py-1"
            onChange={(e) => setSort(e.target.value === "output" ? "output" : "week_pct")}>
            <option value="output">Output tokens</option>
            <option value="week_pct">Weekly %</option>
          </select>
        )}
      </div>
      {rows === null && !err && <p className="mt-2 text-dim text-[12.5px]">Asking your friends…</p>}
      {err && <p className="mt-2 text-warn text-[12.5px]">{err}</p>}
      {rows !== null && rows.length === 0 && (
        <p className="mt-1.5 text-[12.5px] text-dim">
          Add a friend in{" "}
          <button className="text-gold underline underline-offset-2" onClick={() => go({ type: "crew" })}>
            Crew
          </button>{" "}
          and both turn on <span className="text-moon">Share usage</span> to compare. Only numbers are shared, never your chats.
        </p>
      )}
      {rows !== null && rows.length > 0 && (
        <div className="mt-2 grid gap-1.5">
          {all.map((r) => (
            <div key={r.key} className="rounded-lg border border-line bg-night/60 px-3 py-2">
              <div className="flex items-baseline gap-2">
                <span className={r.me ? "font-semibold text-gold" : "font-medium"}>{r.name}</span>
                {r.u && topModel(r.u) && <span className="text-[11.5px] text-faint">mostly {topModel(r.u)}</span>}
                <span className="flex-1" />
                {r.u?.week_pct != null ? (
                  <span className="num text-[13px]">
                    <span className="font-semibold">{Math.round(r.u.week_pct)}%</span> <span className="text-faint text-[11.5px]">of the week</span>
                  </span>
                ) : (
                  <span className="text-[12px] text-faint">{r.note || (r.me ? "No weekly reading yet" : "")}</span>
                )}
              </div>
              {r.u && (
                <>
                  <div className="mt-1.5 h-1.5 rounded-full bg-raise overflow-hidden" title="Weekly % of their own plan">
                    <div className="h-full rounded-full" style={{ width: `${Math.min(100, r.u.week_pct ?? 0)}%`, background: r.me ? "var(--color-gold)" : "var(--color-live)" }} />
                  </div>
                  <div className="mt-1 flex flex-wrap gap-3 text-[11.5px] text-dim num">
                    {r.u.output != null && (
                      <span title="Output tokens written by Claude on their PC this week">
                        {short(r.u.output)} out
                        <span className="inline-block align-middle ml-1.5 h-1 w-16 rounded-full bg-raise overflow-hidden">
                          <span className="block h-full bg-dim/70" style={{ width: `${((r.u.output ?? 0) / maxOut) * 100}%` }} />
                        </span>
                      </span>
                    )}
                    {r.u.messages != null && <span>{short(r.u.messages)} replies</span>}
                    {r.u.five_hour_pct != null && <span>5 h: {Math.round(r.u.five_hour_pct)}%</span>}
                  </div>
                  {r.u.since != null && (
                    <div className="mt-1 text-[11.5px] text-faint">
                      Since {new Date(r.u.since * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}
                    </div>
                  )}
                  {Object.keys(r.u.models ?? {}).length > 0 && (
                    <details className="mt-1 text-xs text-dim">
                      <summary className="cursor-pointer text-gold">Output by model</summary>
                      {Object.entries(r.u.models).sort((a, b) => b[1] - a[1]).map(([model, n]) => (
                        <div key={model} className="mt-1 flex gap-2 justify-between">
                          <span className="truncate">{modelName(model)}</span><span className="num">{n.toLocaleString()}</span>
                        </div>
                      ))}
                    </details>
                  )}
                </>
              )}
            </div>
          ))}
        </div>
      )}
      {rows !== null && rows.length > 0 && (
        <p className="mt-1.5 text-[11.5px] text-faint">
          Each percentage uses that account’s own plan. Output tokens come from each PC’s recorded sessions. Weekly start times may differ. Choose who sees yours in{" "}
          <button className="underline underline-offset-2" onClick={() => go({ type: "crew" })}>
            Crew
          </button>
          .
        </p>
      )}
    </div>
  );
}
