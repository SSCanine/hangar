// The picture library: one place for the pictures you add, used for chats, projects, tools and themes.
// Opened from Settings or Ctrl K to look after them, or from a chat, tool or theme to pick one.

import clsx from "clsx";
import { Crop as CropIcon, ImagePlus, Images, PencilLine, Search, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { refreshRegistry } from "../lib/actions";
import { api, errText } from "../lib/api";
import { imageUrl } from "../lib/chatImages";
import { nameFromFile, type Crop } from "../lib/pictureCrop";
import { copyOf, draw, prepare, squareOf, toBase64, type Drawn } from "../lib/pictureDraw";
import { pictures, useLibrary, type Picture, type Scope } from "../lib/pictures";
import { useStore } from "../lib/store";
import { openMenu, type MenuEntry } from "./ContextMenu";
import { PictureImg } from "./Picture";
import { PictureCropper } from "./PictureCropper";

/** What a picture is being picked for. */
export interface PickFor {
  scope: Scope;
  /** Session or job id, project folder, tool id or theme id. */
  key: string;
  name: string;
  onDone?: () => void;
}

interface Job {
  n: number;
  bytes: Uint8Array<ArrayBuffer>;
  moving: boolean;
  /** Set for a new picture; the others are in the library already. */
  name: string | null;
  of?: Picture;
  /** Crop it for the thing being picked for, and leave the library's own crop alone. */
  once?: boolean;
}

const useOpen = create<{ open: boolean; pick: PickFor | null; jobs: Job[] }>(() => ({ open: false, pick: null, jobs: [] }));
const close = () => useOpen.setState({ open: false, pick: null, jobs: [] });
const toast = (text: string, tone?: "ok" | "bad" | "info") => useStore.getState().toast(text, tone);

/** Opens the library; with `pick`, choosing a picture uses it there. */
export const openPictures = (pick: PickFor | null = null) => useOpen.setState({ open: true, pick, jobs: [] });

const WHAT: Record<Scope, string> = { chat: "the chat", project: "every chat of", tool: "the tool", theme: "the theme" };

/** The Picture entry of a tool's or theme's right-click menu. */
export function pictureMenu(scope: "tool" | "theme", key: string, name: string): MenuEntry {
  const has = !!useStore.getState().pictures[`${scope}s/${key}`];
  return {
    label: "Picture",
    icon: ImagePlus,
    items: [
      { label: has ? "Change the picture…" : "Choose a picture…", icon: Images, onClick: () => openPictures({ scope, key, name }) },
      {
        label: "Take the picture off",
        icon: X,
        disabled: !has,
        onClick: () =>
          useStore.getState().set({
            confirm: {
              title: `Take the picture off ${name}?`,
              body: "The small copy it shows goes to the Recycle Bin. Pictures in the library stay there.",
              action: "Take it off",
              onYes: () => void pictures.give({ scope, key }, null).then(refreshRegistry).catch((e) => toast(errText(e), "bad")),
            },
          }),
      },
    ],
  };
}

const fileBytes = async (path: string) => new Uint8Array(await api.imageRead(path));

/** Gives the picked-for thing its copy, cut from `d`. */
async function use(pick: PickFor, p: Picture, d: Drawn, crop: Crop, from: Crop) {
  const data = toBase64(await copyOf(d, from, pick.scope));
  await pictures.give({ scope: pick.scope, key: pick.key }, { data, picture: p.id, crop, label: pick.name });
  if (pick.scope === "tool" || pick.scope === "theme") await refreshRegistry();
  pick.onDone?.();
  close();
  toast(`${pick.name} has a new picture`, "ok");
}

let jobs = 0;
/** Lines new pictures up for the cropper, one after another. */
async function addFiles(files: File[]) {
  // One thing takes one picture.
  const list = useOpen.getState().pick ? files.slice(0, 1) : files;
  for (const f of list) {
    try {
      const { note, ...ready } = await prepare(f);
      if (note) toast(note, "info");
      if (useOpen.getState().open) useOpen.setState((s) => ({ jobs: [...s.jobs, { n: ++jobs, ...ready, name: nameFromFile(f.name) }] }));
    } catch (e) {
      toast(`${f.name}: ${errText(e)}`, "bad");
    }
  }
}

/** Mounted once in App. Also learns at the start which pictures move. */
export function PictureHost() {
  const { open, pick, jobs: [job] } = useOpen();
  useEffect(() => void pictures.list().catch(() => {}), []);
  if (!open) return null;

  const next = () => useOpen.setState((s) => ({ jobs: s.jobs.slice(1) }));
  async function save(d: Drawn, crop: Crop, name: string) {
    if (job.once && job.of && pick) return use(pick, job.of, d, crop, crop);
    const square = toBase64(await squareOf(d, crop));
    if (job.of) {
      await pictures.recrop(job.of.id, square, crop);
      toast("Cropped again", "ok");
      return next();
    }
    const lib = await pictures.add(name, square, toBase64(job.bytes), crop);
    const added = lib.items.find((p) => p.id === lib.added);
    // From here it is in the library, so trying the same crop again would add it twice.
    next();
    if (pick && added) await use(pick, added, d, crop, crop).catch((e) => toast(errText(e), "bad"));
    else toast(`Added "${name}"`, "ok");
  }

  return (
    <>
      <LibraryDialog pick={pick} />
      {job && (
        <PictureCropper
          key={job.n}
          bytes={job.bytes}
          moving={job.moving}
          name={job.name}
          start={job.of?.crop}
          title={job.of ? `Crop "${job.of.name}"` : "Crop the new picture"}
          note={job.once ? "This crop is only for here; the library keeps its own." : job.of ? "Places that use it already keep the crop they have." : "You can crop it again later."}
          action={pick && (job.once || !job.of) ? "Use it" : job.of ? "Save the crop" : "Add to the library"}
          onSave={save}
          onCancel={next}
        />
      )}
    </>
  );
}

/** "the theme Games", for the list of where a picture is used. */
function placeName(u: Picture["used"][number]): string {
  const reg = useStore.getState().registry;
  const list = u.scope === "tool" ? reg?.tools : u.scope === "theme" ? reg?.themes : undefined;
  return `${WHAT[u.scope]} ${list?.find((x) => x.id === u.key)?.name ?? (u.label || u.key)}`;
}

function LibraryDialog({ pick }: { pick: PickFor | null }) {
  const items = useLibrary((s) => s.items);
  const [loading, setLoading] = useState(true);
  const [q, setQ] = useState("");
  const [over, setOver] = useState(false);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const chooser = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    search.current?.focus();
    void pictures.list().catch((e) => toast(errText(e), "bad")).finally(() => setLoading(false));
    // The cropper and the yes-or-no box lie on top and take Esc and Ctrl+V first.
    const covered = () => useOpen.getState().jobs.length > 0 || !!useStore.getState().confirm;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !covered() && close();
    const onPaste = (e: ClipboardEvent) => {
      const files = [...(e.clipboardData?.files ?? [])];
      if (!files.length || covered()) return;
      e.preventDefault();
      void addFiles(files);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("paste", onPaste);
      before?.focus?.();
    };
  }, []);

  async function crop(p: Picture, once: boolean) {
    try {
      const bytes = await fileBytes(p.original ?? p.path);
      // Without the picture it was cut from, the square itself can still be cropped.
      const of = p.original ? p : { ...p, crop: undefined as unknown as Crop };
      useOpen.setState((s) => ({ jobs: [...s.jobs, { n: ++jobs, bytes, moving: p.moving, name: null, of, once }] }));
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  async function choose(p: Picture) {
    if (!pick || busy) return;
    setBusy(true);
    try {
      const d = await draw(await fileBytes(p.path));
      const { width: side } = d.pic;
      // The kept square is cropped already; a place only needs to know the crop if the picture moves.
      await use(pick, p, d, p.crop, { x: 0, y: 0, side, turns: 0 });
    } catch (e) {
      toast(errText(e), "bad");
      setBusy(false);
    }
  }

  function rename(p: Picture, name: string) {
    setRenaming(null);
    if (name.trim() && name.trim() !== p.name) void pictures.rename(p.id, name).catch((e) => toast(errText(e), "bad"));
  }

  function remove(p: Picture) {
    const used = p.used.map(placeName);
    const some = used.length > 6 ? [...used.slice(0, 5), `${used.length - 5} more`] : used;
    useStore.getState().set({
      confirm: {
        title: `Remove "${p.name}"?`,
        body: `It goes to the Recycle Bin.\n\n${used.length ? `Still used by:\n${some.map((s) => `• ${s}`).join("\n")}\n\nThey keep their own small copy${p.moving ? ", which no longer moves" : ""}.` : "Nothing uses it right now."}`,
        action: "Remove",
        danger: true,
        onYes: () => void pictures.remove(p.id).then(() => toast(`Removed "${p.name}"`, "ok")).catch((e) => toast(errText(e), "bad")),
      },
    });
  }

  function menu(e: React.MouseEvent, p: Picture) {
    // Opened with the keyboard there is no pointer, so the menu goes to the picture.
    const r = e.currentTarget.getBoundingClientRect();
    const at = e.detail || e.clientX ? e : { clientX: r.left + 12, clientY: r.top + 12, preventDefault: () => e.preventDefault(), stopPropagation: () => e.stopPropagation() };
    openMenu(at, [
      pick && { label: `Use it for ${pick.name}`, icon: ImagePlus, onClick: () => void choose(p) },
      pick && { label: "Crop it just for this…", icon: CropIcon, onClick: () => void crop(p, true) },
      { label: "Rename", icon: PencilLine, onClick: () => setRenaming(p.id) },
      { label: "Crop again…", icon: CropIcon, onClick: () => void crop(p, false) },
      "-",
      { label: "Remove…", icon: Trash2, danger: true, onClick: () => remove(p) },
    ]);
  }

  const needle = q.trim().toLowerCase();
  const found = items.filter((p) => p.name.toLowerCase().includes(needle));
  return (
    <div
      className="fixed inset-0 z-[55] bg-night/70 grid place-items-center"
      onMouseDown={close}
      onDragOver={(e) => {
        e.preventDefault(); // a file let go beside the window must not open in place of Hangar
        setOver(e.dataTransfer.types.includes("Files"));
      }}
      onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        void addFiles([...e.dataTransfer.files]);
      }}
    >
      <div
        role="dialog"
        aria-modal
        aria-label={pick ? `Picture for ${pick.name}` : "Picture library"}
        className={clsx("w-[820px] max-w-[94vw] h-[min(700px,90vh)] rounded-2xl bg-panel border flex flex-col", over ? "border-gold" : "border-line")}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <header className="flex items-center gap-3 px-6 pt-5">
          <Images size={20} className="text-gold shrink-0" />
          <h2 className="flex-1 text-[18px] font-semibold truncate">{pick ? `Picture for ${WHAT[pick.scope]} ${pick.name}` : "Picture library"}</h2>
          <label className="relative w-[200px]">
            <Search size={14} className="absolute left-3 top-1/2 -translate-y-1/2 text-dim pointer-events-none" />
            <input
              ref={search}
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Search by name"
              aria-label="Search pictures by name"
              className="w-full h-9 pl-8 pr-3 rounded-lg bg-night border border-line text-[13.5px] placeholder:text-faint focus:outline-none focus:border-gold"
            />
          </label>
          <button onClick={() => chooser.current?.click()} className="h-9 px-4 rounded-lg bg-gold text-night font-medium text-[13.5px] shrink-0">
            Add a picture…
          </button>
          <input
            ref={chooser}
            type="file"
            hidden
            multiple={!pick}
            accept=".png,.jpg,.jpeg,.webp,.gif,.bmp"
            onChange={(e) => {
              void addFiles([...(e.target.files ?? [])]);
              e.target.value = "";
            }}
          />
          <button onClick={close} aria-label="Close" className="w-9 h-9 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise shrink-0">
            <X size={17} />
          </button>
        </header>
        <p className="px-6 pt-2 text-[12.5px] text-dim">
          {pick
            ? "Click a picture to use it, or right-click to crop it just for this. A picture it has now is replaced; its small copy goes to the Recycle Bin."
            : "Click a picture to rename, crop or remove it. To use one, right-click a chat, tool or theme and choose Picture."}{" "}
          Drop or paste pictures here to add them. They stay on this PC, without camera data or location.
        </p>

        <div className="flex-1 min-h-0 overflow-y-auto px-6 py-4">
          {!found.length ? (
            <p className="h-full grid place-items-center text-dim text-[13.5px]">{loading ? "Loading…" : items.length ? `No picture is named like "${q.trim()}".` : "No pictures yet. Add one to start."}</p>
          ) : (
            <ul className="grid grid-cols-[repeat(auto-fill,minmax(132px,1fr))] gap-4">
              {found.map((p) => (
                <li key={p.id} className="min-w-0">
                  <button
                    onClick={(e) => (pick ? void choose(p) : menu(e, p))}
                    onContextMenu={(e) => menu(e, p)}
                    disabled={busy}
                    aria-label={`${p.name}${p.moving ? ", moving" : ""}`}
                    className="relative block w-full aspect-square rounded-xl overflow-hidden bg-night border border-line hover:border-gold/70 focus-visible:border-gold outline-none"
                  >
                    <Tile p={p} />
                    {p.moving && <span className="absolute left-1.5 bottom-1.5 h-5 px-1.5 rounded-md bg-night/80 text-[11px] leading-5">moves</span>}
                  </button>
                  {renaming === p.id ? (
                    <input
                      autoFocus
                      defaultValue={p.name}
                      maxLength={80}
                      aria-label={`New name for ${p.name}`}
                      onFocus={(e) => e.target.select()}
                      onBlur={(e) => rename(p, e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") rename(p, e.currentTarget.value);
                        if (e.key !== "Escape") return;
                        e.stopPropagation();
                        setRenaming(null);
                      }}
                      className="mt-1 w-full h-7 px-2 rounded-md bg-night border border-gold text-[13px] focus:outline-none"
                    />
                  ) : (
                    <p className="mt-1 text-[13px] leading-7 truncate" title={p.name}>
                      {p.name}
                    </p>
                  )}
                  <p className="text-[11.5px] text-dim truncate" title={p.used.map(placeName).join("\n")}>
                    {p.used.length ? `Used in ${p.used.length} ${p.used.length === 1 ? "place" : "places"}` : "Not used"}
                  </p>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
  );
}

function Tile({ p }: { p: Picture }) {
  const [src, setSrc] = useState("");
  useEffect(() => {
    let live = true;
    imageUrl(p.path).then((u) => live && setSrc(u), () => {});
    return () => {
      live = false;
    };
  }, [p.path]);
  return src ? <PictureImg src={src} moving={p.moving && p.original ? { path: p.original, w: p.w, h: p.h, crop: p.crop } : undefined} className="w-full h-full object-contain" /> : null;
}

/** Settings: what the library is, and the way in. */
export function PicturesCard() {
  const count = useLibrary((s) => s.items.length);
  return (
    <section className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-1">
        <Images size={18} className="text-gold" /> Pictures
      </h2>
      <p className="text-[12.5px] text-dim mb-4">One library for the pictures of your chats, projects, tools and themes. Right-click any of them and choose Picture to use one.</p>
      <button onClick={() => openPictures()} className="h-9 px-4 rounded-lg border border-line text-[13.5px] hover:bg-raise">
        Open the picture library{count ? ` (${count})` : ""}
      </button>
    </section>
  );
}
