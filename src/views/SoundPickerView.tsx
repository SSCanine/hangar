// Sound picker: find a sound (your folders, one made here, or free ones online), listen to it, and
// put it in a project's folder. One player at the bottom plays whatever you picked last.
import clsx from "clsx";
import { AudioLines, Dices, ExternalLink, FolderOpen, FolderPlus, Globe, Loader2, Play, Search, Wand2, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { useShallow } from "zustand/react/shallow";
import { api, errText } from "../lib/api";
import { picker, type FileHit, type OnlineHit, type Pick } from "../lib/soundPicker";
import { renderSound, SOUND_KINDS, toBase64, wavFile } from "../lib/soundMake";
import { useStore } from "../lib/store";
import { PathChip } from "../components/PathChip";

interface Chosen {
  key: string;
  name: string;
  from: string;
  pick: Pick;
  src: string;
}

const field = "h-9 px-3 rounded-lg bg-night border border-line focus:outline-none focus:border-gold text-[13.5px]";
const small = "h-8 px-3 rounded-lg text-[13px] flex items-center gap-1.5 bg-raise text-moon hover:text-gold disabled:opacity-40";
const tail = (p: string) => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;
const noKind = (n: string) => n.replace(/\.[a-z0-9]{2,4}$/i, "");
const TYPES: Record<string, string> = { mp3: "audio/mpeg", ogg: "audio/ogg", oga: "audio/ogg", opus: "audio/ogg", flac: "audio/flac", m4a: "audio/mp4", aac: "audio/aac" };

export function SoundPickerView() {
  const toast = useStore((s) => s.toast);
  const chats = useStore(useShallow((s) => s.claudeChats));
  const [tab, setTab] = useState<"mine" | "make" | "online">("mine");
  const [now, setNow] = useState<Chosen | null>(null);
  const [project, setProject] = useState(() => localStorage.getItem("sounds.project") ?? "");
  const [sub, setSub] = useState(() => localStorage.getItem("sounds.sub") ?? "sounds");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<string | null>(null);
  const player = useRef<HTMLAudioElement>(null);
  const blob = useRef("");
  const asked = useRef("");

  // The folders your chats work in, newest first.
  const projects = useMemo(() => [...new Set(chats.map((c) => c.cwd).filter(Boolean))].slice(0, 12), [chats]);

  function show(c: Chosen) {
    if (blob.current && blob.current !== c.src) URL.revokeObjectURL(blob.current);
    blob.current = c.src.startsWith("blob:") ? c.src : "";
    setNow(c);
    setName(noKind(c.name));
    setSaved(null);
  }
  useEffect(() => () => void (blob.current && URL.revokeObjectURL(blob.current)), []);
  useEffect(() => {
    if (now) void player.current?.play().catch(() => {});
  }, [now]);

  async function playFile(h: FileHit) {
    asked.current = h.path;
    try {
      const bytes = await picker.read(h.path);
      // Another one was clicked meanwhile.
      if (asked.current !== h.path) return;
      const kind = h.name.split(".").pop()!.toLowerCase();
      show({ key: h.path, name: h.name, from: h.path, pick: { path: h.path }, src: URL.createObjectURL(new Blob([bytes], { type: TYPES[kind] ?? "audio/wav" })) });
    } catch (e) {
      toast(errText(e), "bad");
    }
  }
  function playMade(id: string) {
    asked.current = "";
    const k = SOUND_KINDS.find((x) => x.id === id)!;
    const wav = wavFile(renderSound(k.make(Math.random)));
    show({ key: `make:${id}`, name: k.label, from: "Made here, free to use", pick: { wav: toBase64(wav) }, src: URL.createObjectURL(new Blob([wav], { type: "audio/wav" })) });
  }
  function playOnline(h: OnlineHit) {
    asked.current = "";
    show({ key: h.url, name: h.title || "Sound", from: `${h.creator || "Unknown author"}, ${h.licence}`, pick: { online: h }, src: h.url });
  }

  const dest = project.trim().replace(/[\\/]+$/, "") + (sub.trim() ? `\\${sub.trim().replace(/^[\\/]+|[\\/]+$/g, "")}` : "");
  async function use() {
    if (!now || busy || !project.trim()) return;
    setBusy(true);
    try {
      setSaved(await picker.use(now.pick, dest, name.trim() || noKind(now.name)));
      localStorage.setItem("sounds.project", project.trim());
      localStorage.setItem("sounds.sub", sub.trim());
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }
  const browse = () => void pickFile({ directory: true, defaultPath: project || undefined }).then((d) => typeof d === "string" && setProject(d));

  return (
    <div className="absolute inset-0 flex flex-col">
      <div className="flex-1 overflow-y-auto min-h-0">
        <div className="max-w-3xl mx-auto px-6 pt-10 pb-8">
          <h1 className="text-[26px] font-semibold">Sound picker</h1>
          <p className="text-dim mt-1 text-[13.5px]">Find a sound, listen to it, then add it to a project.</p>
          <div role="tablist" className="flex gap-1.5 mt-5 mb-4">
            {([["mine", "My sounds", AudioLines], ["make", "Make one", Wand2], ["online", "Free sounds online", Globe]] as const).map(([id, label, Icon]) => (
              <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)} className={clsx("h-9 px-3.5 rounded-lg text-[13.5px] flex items-center gap-2", tab === id ? "bg-raise text-moon" : "text-dim hover:text-moon hover:bg-raise/50")}>
                <Icon size={15} /> {label}
              </button>
            ))}
          </div>
          {/* All three stay mounted, so a search is still there after a look at another tab. */}
          <div hidden={tab !== "mine"}><Mine playing={now?.key} onPlay={(h) => void playFile(h)} /></div>
          <div hidden={tab !== "make"}>
            <p className="text-dim text-[13px] mb-3">Click one until you like it: every click makes a new one.</p>
            <div className="grid grid-cols-3 gap-2">
              {SOUND_KINDS.map((k) => (
                <button key={k.id} onClick={() => playMade(k.id)} className={clsx("h-14 rounded-xl border text-[14px] flex items-center justify-center gap-2", now?.key === `make:${k.id}` ? "border-gold text-gold" : "border-line text-moon hover:border-gold/60")}>
                  <Dices size={15} /> {k.label}
                </button>
              ))}
            </div>
          </div>
          <div hidden={tab !== "online"}><Online playing={now?.key} onPlay={playOnline} /></div>
        </div>
      </div>

      {now && (
        <div className="shrink-0 border-t border-line bg-panel px-6 py-4 text-[13.5px]">
          <div className="max-w-3xl mx-auto space-y-3">
            <div className="flex items-center gap-4">
              <div className="min-w-0 w-56">
                <div className="font-medium truncate" title={now.name}>{now.name}</div>
                <div className="text-faint text-[12.5px] truncate" title={now.from}>{now.from}</div>
              </div>
              <audio ref={player} src={now.src} controls onError={() => toast("This sound couldn't be played", "bad")} className="flex-1 min-w-0 h-10" />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <input aria-label="File name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Name" className={clsx(field, "w-44")} />
              <span className="text-faint">in</span>
              <input aria-label="Project folder" list="sound-projects" value={project} onChange={(e) => setProject(e.target.value)} placeholder="Project folder" className={clsx(field, "flex-1 min-w-48 font-mono text-[12.5px]")} />
              <datalist id="sound-projects">{projects.map((p) => <option key={p} value={p}>{tail(p)}</option>)}</datalist>
              <button title="Pick a folder" onClick={browse} className={small}><FolderOpen size={14} /></button>
              <span className="text-faint">\</span>
              <input aria-label="Folder inside the project" value={sub} onChange={(e) => setSub(e.target.value)} className={clsx(field, "w-28 font-mono text-[12.5px]")} />
              <button onClick={() => void use()} disabled={busy || !project.trim()} className="h-9 px-4 rounded-lg bg-gold text-night font-medium disabled:opacity-40">{busy ? "Adding…" : "Add to project"}</button>
            </div>
            {saved && (
              <p className="flex flex-wrap items-center gap-2 text-dim">
                Saved as <PathChip path={saved} />
                {"online" in now.pick && <span>Its author and licence are in SOUND-CREDITS.txt next to it.</span>}
              </p>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function Row({ on, title, line, right, onPlay }: { on: boolean; title: string; line: string; right?: ReactNode; onPlay: () => void }) {
  return (
    <div className={clsx("flex items-center rounded-lg", on ? "bg-raise" : "hover:bg-raise/50")}>
      <button onClick={onPlay} className="flex-1 min-w-0 flex items-center gap-3 px-3 py-2 text-left">
        <Play size={14} className={on ? "text-gold" : "text-faint"} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13.5px]">{title}</span>
          <span className="block truncate text-[12.5px] text-faint">{line}</span>
        </span>
      </button>
      {right}
    </div>
  );
}

function Mine({ playing, onPlay }: { playing?: string; onPlay: (h: FileHit) => void }) {
  const toast = useStore((s) => s.toast);
  const [folders, setFolders] = useState<string[] | null>(null);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<{ hits: FileHit[]; more: boolean } | null>(null);
  useEffect(() => void picker.folders().then(setFolders, () => setFolders([])), []);
  useEffect(() => {
    if (!folders?.length) return setFound(null);
    let alive = true;
    const t = setTimeout(() => void picker.search(query).then((r) => alive && setFound(r), (e) => alive && toast(errText(e), "bad")), 250);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [query, folders, toast]);
  const save = (f: string[]) => void picker.setFolders(f).then(setFolders, (e) => toast(errText(e), "bad"));
  const add = () => void pickFile({ directory: true, title: "A folder with sounds" }).then((d) => typeof d === "string" && save([...(folders ?? []), d]));
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        {folders?.map((f) => (
          <span key={f} title={f} className="h-8 pl-3 pr-1 rounded-lg border border-line text-[13px] flex items-center gap-1.5">
            {tail(f)}
            <button aria-label={`Stop searching ${f}`} title="Stop searching this folder (nothing is deleted)" onClick={() => save(folders.filter((x) => x !== f))} className="w-6 h-6 grid place-items-center rounded text-faint hover:text-moon"><X size={13} /></button>
          </span>
        ))}
        <button onClick={add} className={small}><FolderPlus size={14} /> Add a folder</button>
      </div>
      {folders?.length === 0 && <p className="text-dim text-[13.5px]">Add a folder that has sounds in it. Hangar only looks in the folders you add.</p>}
      {!!folders?.length && <input autoFocus value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search by name or folder" className={clsx(field, "w-full")} />}
      {found?.hits.map((h) => <Row key={h.path} on={playing === h.path} title={h.name} line={[h.place, `${Math.max(1, Math.round(h.size / 1000))} KB`].filter(Boolean).join(", ")} onPlay={() => onPlay(h)} />)}
      {found && !found.hits.length && <p className="text-dim text-[13.5px]">{query ? "No sound with that name." : "No sounds in these folders."}</p>}
      {found?.more && <p className="text-faint text-[12.5px]">There are more. Type a word to narrow it down.</p>}
    </div>
  );
}

function Online({ playing, onPlay }: { playing?: string; onPlay: (h: OnlineHit) => void }) {
  const toast = useStore((s) => s.toast);
  const [query, setQuery] = useState("");
  const [sell, setSell] = useState(true);
  const [busy, setBusy] = useState(false);
  const [got, setGot] = useState<{ query: string; sell: boolean; page: number; pages: number; hits: OnlineHit[] } | null>(null);
  async function look(q: string, s: boolean, page: number) {
    if (!q.trim() || busy) return;
    setBusy(true);
    try {
      const r = await picker.online(q, s, page);
      setGot((old) => ({ query: q, sell: s, page, pages: r.pages ?? 1, hits: page > 1 && old ? [...old.hits, ...r.hits.filter((h) => !old.hits.some((o) => o.url === h.url))] : r.hits }));
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="space-y-3">
      <form className="flex gap-2" onSubmit={(e) => (e.preventDefault(), void look(query, sell, 1))}>
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Door slam, rain, coin…" aria-label="Search free sounds" className={clsx(field, "flex-1")} />
        <button disabled={busy || !query.trim()} className="h-9 px-4 rounded-lg bg-gold text-night font-medium flex items-center gap-2 disabled:opacity-40">{busy ? <Loader2 size={14} className="animate-spin" /> : <Search size={14} />} Search</button>
      </form>
      <label className="flex items-center gap-2 text-[13px] text-dim">
        <input type="checkbox" checked={sell} onChange={(e) => setSell(e.target.checked)} /> Only sounds I may change and use in something I sell
      </label>
      <p className="text-faint text-[12.5px]">Searches openverse.org. Playing one loads it from the site it's on.</p>
      {got?.hits.map((h) => (
        <Row
          key={h.url}
          on={playing === h.url}
          title={h.title || "Untitled"}
          line={[h.creator, h.licence, h.source, h.ms ? `${Math.max(1, Math.round(h.ms / 1000))} s` : ""].filter(Boolean).join(", ")}
          onPlay={() => onPlay(h)}
          right={
            <button title="Open its page" aria-label="Open its page" onClick={() => void api.openUrl(h.page).catch((e) => toast(errText(e), "bad"))} className="w-9 h-9 grid place-items-center text-faint hover:text-gold"><ExternalLink size={14} /></button>
          }
        />
      ))}
      {got && !got.hits.length && <p className="text-dim text-[13.5px]">Nothing found for “{got.query}”.</p>}
      {got && got.page < Math.min(got.pages, 12) && <button disabled={busy} onClick={() => void look(got.query, got.sell, got.page + 1)} className={small}>Show more</button>}
    </div>
  );
}
