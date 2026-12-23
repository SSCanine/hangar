// Crew > Shared folders: folders I share, and my copies of folders friends share. The rules
// (three-way comparison, kept old copies, what needs a click) live in crates/crew/src/folder.
import clsx from "clsx";
import { ArrowDownToLine, ArrowUpFromLine, ChevronDown, FilePlus2, Folder, FolderOpen, FolderSync, History, Pause, Plus, TriangleAlert, Users } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { open as pick } from "@tauri-apps/plugin-dialog";
import { api, errText } from "../lib/api";
import { ago, crew, type CrewPeer } from "../lib/crew";
import { counts, itemLabel, LIMITS, logText, size, summary, type CrewFolders as Data, type FolderCopy, type SharedFolder } from "../lib/crewFolders";
import { useStore } from "../lib/store";
import { card, ghost, PeerPicker, primary, Section, useRun } from "./crewUi";

const input = "h-9 bg-night border border-line rounded-md px-2.5 text-[13.5px] outline-none focus:border-gold";
const small = "shrink-0 whitespace-nowrap h-7 px-2 rounded-md text-[12.5px] inline-flex items-center gap-1.5 text-dim hover:text-moon hover:bg-raise disabled:opacity-40";

function Switch({ on, label, title, disabled, onChange }: { on: boolean; label: string; title?: string; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <button role="switch" aria-checked={on} title={title} disabled={disabled} onClick={() => onChange(!on)} className="inline-flex items-center gap-2 text-[12.5px] text-dim hover:text-moon disabled:opacity-40">
      <span className={clsx("relative w-8 h-[18px] rounded-full shrink-0 transition-colors", on ? "bg-gold" : "bg-raise border border-line")}>
        <span className={clsx("absolute top-[3px] w-3 h-3 rounded-full transition-all", on ? "left-[17px] bg-night" : "left-[3px] bg-dim")} />
      </span>
      {label}
    </button>
  );
}

function useOpen() {
  const toast = useStore((s) => s.toast);
  return (path: string) => void api.revealPath(path).catch((e) => toast(errText(e), "bad"));
}

const pickDir = (title: string) => pick({ directory: true, title }).then((d) => (typeof d === "string" ? d : null));
const pickFiles = () => pick({ multiple: true, title: "Add files to the folder" }).then((f) => (Array.isArray(f) ? f : f ? [f] : []));

function ShareForm({ peers, home, onDone }: { peers: CrewPeer[]; home: string; onDone: () => void }) {
  const { busy, run } = useRun();
  const [title, setTitle] = useState("");
  const [path, setPath] = useState("");
  const [who, setWho] = useState<string[]>([]);
  const [send, setSend] = useState(false);
  const share = async () => {
    const id = await crew.folderShare(title.trim(), path.trim(), who);
    if (send) for (const p of who) await crew.folderCanSend(id, p, true);
    return true;
  };
  return (
    <div className={clsx(card, "mb-2 space-y-3")}>
      <div className="text-[13.5px] font-medium">Share a folder</div>
      <div className="flex gap-2">
        <input aria-label="Folder name" value={title} onChange={(e) => setTitle(e.target.value)} maxLength={80} placeholder="Name, like Bag addon" className={clsx(input, "w-56")} />
        <input
          aria-label="Folder on this PC"
          value={path}
          onChange={(e) => setPath(e.target.value)}
          placeholder={`New folder in ${home}`}
          className={clsx(input, "flex-1 min-w-0 font-mono text-[12.5px]")}
        />
        <button
          className={ghost}
          onClick={() =>
            void pickDir("Pick a folder to share").then((d) => {
              if (!d) return;
              setPath(d);
              setTitle((t) => t || d.split(/[\\/]/).filter(Boolean).pop() || "");
            })
          }
        >
          <FolderOpen size={14} /> Browse
        </button>
      </div>
      <div>
        <div className="text-[12.5px] text-dim mb-1.5">With</div>
        <PeerPicker peers={peers} chosen={who} onChange={setWho} />
      </div>
      <Switch on={send} onChange={setSend} label="They can change files too" />
      <p className="text-[12px] text-faint">
        They see everything in this folder and nothing outside it. Git's own folder, .env files, keys and installed packages are left out. Your folder's path is never shown to them.
      </p>
      <div className="flex justify-end gap-1.5">
        <button className={ghost} onClick={onDone}>
          Cancel
        </button>
        <button className={primary} disabled={(!title.trim() && !path.trim()) || !who.length || !!busy} onClick={() => void run("s", share, "Folder shared").then((ok) => ok && onDone())}>
          Share
        </button>
      </div>
    </div>
  );
}

function Mine({ f, peers, reload }: { f: SharedFolder; peers: CrewPeer[]; reload: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((s) => s.set);
  const openPath = useOpen();
  const [editing, setEditing] = useState(false);
  const [who, setWho] = useState<string[]>([]);
  return (
    <div className="rounded-xl border border-line bg-night p-3.5">
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
        <Folder size={15} className="text-gold shrink-0" />
        <span className="font-medium text-[13.5px] truncate">{f.title}</span>
        <span className="text-[12px] text-faint shrink-0">you share this</span>
        <span className="flex-1" />
        <button
          className={small}
          disabled={!f.there || !!busy}
          onClick={() => void pickFiles().then((p) => (p.length ? run("add", () => crew.folderAdd(null, f.id, p), p.length === 1 ? "File added" : `${p.length} files added`).then(reload) : undefined))}
        >
          <FilePlus2 size={13} /> Add files
        </button>
        <button className={small} disabled={!f.there} onClick={() => openPath(f.path)}>
          <FolderOpen size={13} /> Open
        </button>
        {f.old && (
          <button className={small} title="Files that were replaced or deleted, as they were before" onClick={() => openPath(f.old)}>
            <History size={13} /> Old copies
          </button>
        )}
        <button className={small} onClick={() => (setWho(f.members.map((m) => m.peer)), setEditing((v) => !v))}>
          <Users size={13} /> People
        </button>
        <button
          className={small}
          onClick={() =>
            set({
              confirm: {
                title: `Stop sharing ${f.title}?`,
                body: "Your folder stays as it is. Everyone stops getting updates right away and keeps the copy they have.",
                action: "Stop sharing",
                danger: true,
                onYes: () => void run("u", () => crew.folderUnshare(f.id), "Stopped sharing").then(reload),
              },
            })
          }
        >
          Stop
        </button>
      </div>
      <p className="text-[12px] text-faint mt-1.5 font-mono truncate" title={f.path}>
        {f.path}
      </p>
      {!f.there && <p className="text-[12.5px] text-bad mt-1.5">This folder isn't there right now. Nobody's copy changes until it's back.</p>}
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 mt-2.5">
        {f.members.length === 0 && <span className="text-[12.5px] text-faint">Shared with no one yet.</span>}
        {f.members.map((m) => (
          <span key={m.peer} className="inline-flex items-center gap-2 text-[12.5px]">
            <span className="text-moon">{m.name}</span>
            <Switch
              on={m.can_send}
              label="can change files"
              title={m.can_send ? `${m.name}'s changes go into your folder. What they replace is kept in Old copies.` : `${m.name} can only read this folder.`}
              onChange={(on) => void run("c", () => crew.folderCanSend(f.id, m.peer, on), on ? `${m.name} can now change files in ${f.title}` : `${m.name} can only read ${f.title} now`).then(reload)}
            />
          </span>
        ))}
      </div>
      {editing && (
        <div className="mt-3 space-y-2">
          <PeerPicker peers={peers} chosen={who} onChange={setWho} />
          <div className="flex justify-end gap-1.5">
            <button className={ghost} onClick={() => setEditing(false)}>
              Cancel
            </button>
            <button className={primary} disabled={!!busy} onClick={() => void run("m", () => crew.folderMembers(f.id, who), "Updated").then(() => (setEditing(false), reload()))}>
              Save
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

function Copy({ c, reload }: { c: FolderCopy; reload: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((s) => s.set);
  const toast = useStore((s) => s.toast);
  const openPath = useOpen();
  const k = counts(c);
  const s = summary(c);
  const [open, setOpen] = useState(false);
  // What a click would approve is always on screen before the click.
  const show = open || k.clash > 0 || k.waiting > 0;
  const tone = { ok: "text-live", busy: "text-gold", warn: "text-warn", bad: "text-bad" }[s.tone];
  const sync = (what: "get" | "send" | "check", done?: string) => void run(what, () => crew.folderSync(c.peer, c.share, what, c.items.filter((i) => i.needs_ok)), done).then(reload);
  return (
    <div className="rounded-xl border border-line bg-night p-3.5">
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
        <FolderSync size={15} className="text-gold shrink-0" />
        <span className="font-medium text-[13.5px] truncate">{c.title}</span>
        <span className="text-[12px] text-faint shrink-0">
          from {c.owner}
          {c.files > 0 && ` · ${c.files} files, ${size(c.total)}`}
        </span>
        <span className="flex-1" />
        <button
          className={small}
          disabled={!!busy}
          onClick={() => void pickFiles().then((p) => (p.length ? run("add", () => crew.folderAdd(c.peer, c.share, p), "Added").then(reload) : undefined))}
        >
          <FilePlus2 size={13} /> Add files
        </button>
        <button className={small} onClick={() => openPath(c.path)}>
          <FolderOpen size={13} /> Open
        </button>
        {c.old && (
          <button className={small} title="Files that were replaced or deleted, as they were before" onClick={() => openPath(c.old)}>
            <History size={13} /> Old copies
          </button>
        )}
        <button
          className={small}
          onClick={() =>
            set({
              confirm: {
                title: `Stop following ${c.title}?`,
                body: `Your copy stays where it is, with everything in it. It just stops getting ${c.owner}'s updates.`,
                action: "Stop following",
                onYes: () => void run("u", () => crew.folderUnfollow(c.peer, c.share), "Stopped following").then(reload),
              },
            })
          }
        >
          Stop
        </button>
      </div>
      <p className="text-[12px] text-faint mt-1.5 font-mono truncate" title={c.path}>
        {c.path}
      </p>
      <div className="flex flex-wrap items-center gap-3 mt-2.5">
        <Switch
          on={c.auto}
          label="Update automatically"
          title={`${c.owner}'s changes arrive by themselves, within about 15 seconds while both apps are open. Programs and scripts still wait for a click.`}
          onChange={(on) => void run("auto", () => crew.folderAuto(c.peer, c.share, on)).then(reload)}
        />
        {c.can_send && (
          <Switch
            on={c.auto && c.auto_send}
            disabled={!c.auto}
            label="Send mine too"
            title={`Everything you add, change or delete in this folder goes to ${c.owner} by itself, including files already in it.`}
            onChange={(on) => void run("send", () => crew.folderAutoSend(c.peer, c.share, on)).then(reload)}
          />
        )}
        <span className={clsx("text-[12.5px]", tone)}>{s.text}</span>
        {s.tone === "ok" && <span className="text-[12px] text-faint">checked {ago(c.checked)}</span>}
        <span className="ml-auto flex items-center gap-1.5">
        {c.items.length > 0 && !k.clash && !k.waiting && (
          <button className={small} aria-expanded={show} onClick={() => setOpen((v) => !v)}>
            <ChevronDown size={13} className={clsx("transition-transform", show && "rotate-180")} /> Files
          </button>
        )}
        {k.send > 0 && (
          <button className={ghost} disabled={!!busy || !!c.moving} onClick={() => sync("send", `Sent to ${c.owner}`)}>
            <ArrowUpFromLine size={14} /> Send changes ({k.send})
          </button>
        )}
        {c.moving ? (
          <button className={ghost} title="Stops here and turns automatic updates off. The next update goes on from there." onClick={() => void crew.folderPause(c.peer, c.share).then(reload, (e) => toast(errText(e), "bad"))}>
            <Pause size={14} /> Pause
          </button>
        ) : k.get > 0 ? (
          <button className={primary} disabled={!!busy} onClick={() => sync("get", "Updated")}>
            <ArrowDownToLine size={14} /> Get updates ({k.get})
          </button>
        ) : (
          <button className={ghost} disabled={!!busy} onClick={() => sync("check")}>
            {busy === "check" ? "Checking…" : "Check now"}
          </button>
        )}
        </span>
      </div>
      {c.over > 0 && (
        <p className="text-[12.5px] text-faint mt-2">
          {c.over === 1 ? "1 file is" : `${c.over} files are`} over the size limit here or on {c.owner}'s PC, so {c.over === 1 ? "it's" : "they're"} left out.
        </p>
      )}
      {c.note && <p className="text-[12.5px] text-warn mt-2">{c.note}</p>}
      {show && c.items.length > 0 && (
        <ul className="mt-2.5 border-t border-line pt-2 max-h-64 overflow-y-auto">
          {c.items.map((i) => (
            <li key={i.path} className="flex items-center gap-2.5 min-h-8 text-[12.5px]">
              {(i.what === "clash" || i.needs_ok) && <TriangleAlert size={13} className="text-warn shrink-0" />}
              <span className="font-mono text-moon truncate" title={i.path}>
                {i.path}
              </span>
              <span className="text-faint shrink-0">{itemLabel(i, c.owner, c.can_send)}</span>
              <span className="flex-1" />
              {i.what !== "get" && i.what !== "remove" && (
                <button className={small} title="Your version goes to Old copies" disabled={!!busy || !!c.moving} onClick={() => void run("p", () => crew.folderPick(c.peer, c.share, i, true)).then(reload)}>
                  Use {c.owner}'s
                </button>
              )}
              {i.what === "clash" && (
                <button className={small} disabled={!!busy || !!c.moving} onClick={() => void run("p", () => crew.folderPick(c.peer, c.share, i, false)).then(reload)}>
                  Keep mine
                </button>
              )}
            </li>
          ))}
          {c.more > 0 && <li className="text-[12.5px] text-faint py-1">and {c.more} more</li>}
        </ul>
      )}
    </div>
  );
}

/** A folder a friend shares that I don't have yet: pick where it goes. */
export function FolderOffer({ peer, owner, share, title, canSend, home, reload }: { peer: string; owner: string; share: string; title: string; canSend: boolean; home: string; reload: () => void }) {
  const { busy, run } = useRun();
  const [open, setOpen] = useState(false);
  const [dest, setDest] = useState("");
  const [auto, setAuto] = useState(true);
  return (
    <div className="rounded-xl border border-line bg-night px-3.5 py-1.5">
      <div className="flex items-center gap-2.5 min-h-8">
        <Folder size={15} className="text-gold" />
        <span className="font-medium text-[13.5px]">{title}</span>
        <span className="text-[12px] text-faint">{canSend ? "folder · you can change files" : "folder · read only"}</span>
        <span className="flex-1" />
        {!open && (
          <button className={primary} onClick={() => setOpen(true)}>
            Get a copy
          </button>
        )}
      </div>
      {open && (
        <div className="space-y-3 pt-2 pb-2">
          <div className="flex gap-2">
            <input aria-label="Where the copy goes" value={dest} onChange={(e) => setDest(e.target.value)} placeholder={`New folder in ${home}`} className={clsx(input, "flex-1 min-w-0 font-mono text-[12.5px]")} />
            <button className={ghost} onClick={() => void pickDir("Pick the folder that becomes the copy").then((d) => d && setDest(d))}>
              <FolderOpen size={14} /> Browse
            </button>
          </div>
          <p className="text-[12px] text-faint">
            The files go straight into this folder. For a game addon, pick the addon's own folder. Files you already have there are kept: any that differ wait for you to choose.
          </p>
          <div className="flex items-center gap-1.5">
            <Switch on={auto} onChange={setAuto} label="Update automatically" />
            <span className="flex-1" />
            <button className={ghost} onClick={() => setOpen(false)}>
              Cancel
            </button>
            <button className={primary} disabled={!!busy} onClick={() => void run("f", () => crew.folderFollow(peer, share, dest.trim(), auto), `Copying ${owner}'s ${title}`).then((p) => p && reload())}>
              Get a copy
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/** The folders, refreshed when Crew says something moved. */
export function useCrewFolders(tick: unknown): [Data | null, () => void] {
  const [data, setData] = useState<Data | null>(null);
  const load = useCallback(() => void crew.folders().then((d) => setData(d ?? null)).catch(() => {}), []);
  useEffect(load, [load, tick]);
  return [data, load];
}

export function CrewFolders({ data, peers, reload }: { data: Data | null; peers: CrewPeer[]; reload: () => void }) {
  const { run } = useRun();
  const [adding, setAdding] = useState(false);
  if (!data) return null;
  return (
    <Section
      title="Shared folders"
      hint="Swap files with people you paired with. Copies can update by themselves, and nothing is replaced without keeping the old version."
      actions={
        <button className={ghost} onClick={() => setAdding((v) => !v)}>
          <Plus size={14} /> Share a folder
        </button>
      }
    >
      {adding && <ShareForm peers={peers} home={data.home} onDone={() => (setAdding(false), reload())} />}
      {!data.mine.length && !data.copies.length && !adding && <p className="text-[13px] text-faint">No shared folders yet. Folders friends share show up under Shared with you.</p>}
      <div className="grid gap-1.5">
        {data.copies.map((c) => (
          <Copy key={`${c.peer}/${c.share}`} c={c} reload={reload} />
        ))}
        {data.mine.map((f) => (
          <Mine key={f.id} f={f} peers={peers} reload={reload} />
        ))}
      </div>
      <p className="text-[12px] text-faint mt-2">
        New folders go in <span className="font-mono">{data.home}</span>{" "}
        <button className="underline hover:text-moon" onClick={() => void pickDir("Pick where new shared folders go").then((d) => (d ? run("h", () => crew.folderHome(d), "Saved").then(reload) : undefined))}>
          Change
        </button>
        <label className="ml-4 whitespace-nowrap" title="Bigger files are left out, both ways. Your friend's own limit counts too.">
          Largest file{" "}
          <select
            value={data.max_file}
            onChange={(e) => void run("max", () => crew.folderMax(Number(e.target.value)), "Saved").then(reload)}
            className="bg-night border border-line rounded-md px-1.5 h-6 text-[12px] text-dim outline-none focus:border-gold"
          >
            {[...new Set([...LIMITS, data.max_file])].sort((a, b) => a - b).map((b) => (
              <option key={b} value={b}>
                {size(b)}
              </option>
            ))}
          </select>
        </label>
      </p>
      {data.log.length > 0 && (
        <div className="mt-3">
          <div className="text-[12px] text-faint mb-1.5">Recent changes</div>
          <div className="grid gap-1">
            {data.log.slice(0, 6).map((l) => (
              <div key={`${l.at}-${l.kind}-${l.share}`} className="flex items-center gap-2 text-[12.5px] text-dim px-1">
                <span className="truncate" title={l.files.join("\n")}>
                  {logText(l)}
                </span>
                <span className="text-faint shrink-0">· {l.title}</span>
                <span className="flex-1" />
                <span className="text-faint shrink-0">{ago(l.at)}</span>
              </div>
            ))}
          </div>
        </div>
      )}
    </Section>
  );
}
