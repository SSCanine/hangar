// Files and folders on this PC named in an assistant's reply: a path in the text becomes a chip
// (PathChip), a markdown link to a file stays a link (FileLink). Click opens a document, page,
// picture or recording in its own app; anything else, and every folder, shows in Explorer. The
// right-click menu opens, shows or copies the path. One that isn't on this PC is crossed out.
import { useEffect, useState, type MouseEvent, type ReactNode } from "react";
import clsx from "clsx";
import { Copy, ExternalLink, FileText, FileX, Folder, FolderOpen } from "lucide-react";
import { api, errText, type LocalPathKind } from "../lib/api";
import { canOpenFile } from "../lib/localPaths";
import { useStore } from "../lib/store";
import { openMenu } from "./ContextMenu";

// One existence check per path every 20 s, batched across every path on screen.
const FRESH_MS = 20_000;
const known = new Map<string, { kind: LocalPathKind; at: number }>();
const waiting = new Map<string, ((k: LocalPathKind | null) => void)[]>();
let timer: number | undefined;

function flush() {
  timer = undefined;
  const batch = [...waiting];
  waiting.clear();
  api.localPathsInfo(batch.map(([p]) => p)).then(
    (kinds) => {
      const at = Date.now();
      batch.forEach(([p, done], i) => {
        const kind = kinds[i] ?? "missing";
        known.set(p, { kind, at });
        done.forEach((f) => f(kind));
      });
    },
    // Couldn't ask: leave them plain; a click still checks the path.
    () => batch.forEach(([, done]) => done.forEach((f) => f(null))),
  );
}

function cached(path: string): LocalPathKind | null {
  const hit = known.get(path);
  return hit && Date.now() - hit.at < FRESH_MS ? hit.kind : null;
}

function lookup(path: string): Promise<LocalPathKind | null> {
  const hit = cached(path);
  if (hit) return Promise.resolve(hit);
  return new Promise((resolve) => {
    const list = waiting.get(path);
    if (list) list.push(resolve);
    else waiting.set(path, [resolve]);
    timer ??= window.setTimeout(flush, 40);
  });
}

/** What a path points at, and what clicking and right-clicking it do. */
function useLocalFile(path: string) {
  const [kind, setKind] = useState<LocalPathKind | null>(() => cached(path));
  useEffect(() => {
    let live = true;
    void lookup(path).then((k) => live && setKind(k));
    return () => {
      live = false;
    };
  }, [path]);

  const missing = kind === "missing" || kind === "invalid";
  const opens = kind !== "dir" && canOpenFile(path);
  const act = (openFile: boolean) =>
    void api.revealLocal(path, openFile).catch((err) => {
      const msg = errText(err);
      useStore.getState().toast(msg, "bad");
      if (msg.startsWith("Not found")) {
        known.set(path, { kind: "missing", at: Date.now() });
        setKind("missing");
      }
    });
  const onClick = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (!missing) act(opens);
  };
  const onContextMenu = (e: MouseEvent) =>
    openMenu(e, [
      !missing && opens && { label: "Open", icon: ExternalLink, onClick: () => act(true) },
      !missing && { label: kind === "dir" ? "Open folder" : "Show in Explorer", icon: FolderOpen, onClick: () => act(false) },
      {
        label: "Copy path",
        icon: Copy,
        onClick: () => void api.clipboardSet(path).then(() => useStore.getState().toast("Path copied", "ok"), (err) => useStore.getState().toast(errText(err), "bad")),
      },
    ]);
  const title = missing ? `Not found on this PC: ${path}` : `${opens ? "Open" : kind === "dir" ? "Open folder" : "Show in Explorer"}: ${path}`;
  return { kind, missing, onClick, onContextMenu, title };
}

export function PathChip({ path, code, children }: { path: string; code?: boolean; children?: ReactNode }) {
  const { kind, missing, onClick, onContextMenu, title } = useLocalFile(path);
  const Icon = missing ? FileX : kind === "dir" ? Folder : FileText;
  return (
    <span className={clsx("path-chip", code && "path-chip-code", missing && "path-chip-missing")} onContextMenu={onContextMenu} title={title}>
      <button type="button" disabled={missing} onClick={onClick}>
        <Icon size={12} aria-hidden className="path-chip-icon" />
        <span className="path-chip-text">{children ?? path}</span>
      </button>
    </span>
  );
}

/** A markdown link to a file or folder on this PC. */
export function FileLink({ path, children }: { path: string; children?: ReactNode }) {
  const { missing, onClick, onContextMenu, title } = useLocalFile(path);
  return (
    // No real address: a middle click would open it in Hangar's own window.
    <a href="#" role="button" aria-disabled={missing} className={clsx(missing && "file-missing")} title={title} onClick={onClick} onAuxClick={(e) => e.preventDefault()} onContextMenu={onContextMenu}>
      {children}
    </a>
  );
}
