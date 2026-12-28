// Local Windows paths in assistant replies (D:\notes\x.md, C:/work/out/, "C:\Program Files\x") become
// chips that show the file or folder in Explorer. Drive paths only: looking up a network path
// (\\server\share) named in a message would make this PC sign in to that server by itself.
// findLocalPaths() finds them in plain text; remarkLocalPaths() swaps them into the markdown tree
// as <span data-hangar-path> nodes that markdown.tsx renders as chips.
// No imports: tests/localPaths.test.ts runs this file straight under Node.

export interface PathHit {
  start: number;
  end: number;
  path: string;
}

// Characters a path can't hold (plus whitespace and backticks, which end a path in running text).
// The lookbehind stops matches inside words, URLs (https://), escapes (\d:) and other paths.
const DRIVE = /(?<![\p{L}\p{N}_\\/:.\-])[A-Za-z]:[\\/][^\s<>"|?*:`]*/gu;
// Quoted paths may hold spaces: "C:\Program Files\x", 'D:\a b\'.
const QUOTED = /(?<![\p{L}\p{N}])(["'“‘])([A-Za-z]:[\\/][^"'“”‘’\n<>|?*]*?)(["'”’])/gu;
const CLOSERS: Record<string, string> = { ")": "(", "]": "[", "}": "{" };

/** Drop sentence punctuation and unbalanced closing brackets from the end of a path in prose. */
function trimTail(p: string): string {
  for (;;) {
    const last = p[p.length - 1];
    if (/[.,;!?'"’”]/.test(last)) {
      p = p.slice(0, -1);
      continue;
    }
    const open = CLOSERS[last];
    if (open && p.split(open).length < p.split(last).length) {
      p = p.slice(0, -1);
      continue;
    }
    return p;
  }
}

/** A drive path needs something after the root unless it is a bare drive (D:\). */
function plausible(p: string): boolean {
  return /^[A-Za-z]:[\\/](?:$|[^\\/])/.test(p);
}

/** Every local path in a piece of running text, in order, never overlapping. */
export function findLocalPaths(text: string): PathHit[] {
  const hits: PathHit[] = [];
  const taken = (s: number, e: number) => hits.some((h) => s < h.end && e > h.start);
  for (const m of text.matchAll(QUOTED)) {
    const closeOk = { '"': '"', "'": "'", "“": "”", "‘": "’" }[m[1]] === m[3];
    const path = m[2].replace(/\s+$/, "");
    if (!closeOk || !plausible(path)) continue;
    const start = m.index! + 1;
    hits.push({ start, end: start + path.length, path });
  }
  for (const m of text.matchAll(DRIVE)) {
    const path = trimTail(m[0]);
    const start = m.index!;
    const end = start + path.length;
    if (!plausible(path) || taken(start, end)) continue;
    hits.push({ start, end, path });
  }
  return hits.sort((a, b) => a.start - b.start);
}

/** The path when a whole code span or code block is one path (spaces allowed), else null.
 *  `C:\a b\c.md` counts; `cd C:\x`, regexes and URLs don't. */
export function wholePath(code: string): string | null {
  let s = code.trim();
  const q = /^(["'])(.*)\1$/.exec(s);
  if (q) s = q[2];
  if (!s || s.includes("\n")) return null;
  if (/&&|\s(?:--?|\/)[A-Za-z]/.test(s)) return null; // a command line: C:\x.exe --flag, C:\a && b
  return /^[A-Za-z]:[\\/][^<>"|?*:`\n]*$/.test(s) && plausible(s) ? s : null;
}

// Files a click may hand to their default app (Rust re-checks: local_files.rs OPENABLE).
const OPENABLE = /\.(html?|md|markdown|txt|log|pdf|png|jpe?g|gif|webp|bmp|svg|mp4|webm|mov|mp3|wav|flac|ogg|m4a)$/i;

/** Documents, pages, pictures, sound and video open; programs and scripts only show in Explorer. */
export function canOpenFile(path: string): boolean {
  return OPENABLE.test(path);
}

// ---- markdown (mdast) side ------------------------------------------------------------------

interface MdNode {
  type: string;
  value?: string;
  lang?: string | null;
  children?: MdNode[];
  position?: { start: { offset?: number }; end: { offset?: number } };
  data?: Record<string, unknown>;
}

const PUNCT = /[!-/:-@[-`{-~]/;

/** Line up a text node's markdown source with its parsed value: map[i] is the value index for
 *  source index i. Markdown eats one backslash of `\_`, `\\`, `\[` (CommonMark escapes) and
 *  turns `&amp;` into `&`; a Windows path needs the source as written. Null when they don't line up. */
export function alignSource(src: string, value: string): number[] | null {
  const map: number[] = new Array(src.length + 1);
  let i = 0;
  let j = 0;
  while (i < src.length) {
    map[i] = j;
    // An entity the parser decoded (unknown names like &xyz; stay as written).
    const ent = src[i] === "&" ? /^&(?:#\d{1,7}|#x[0-9a-f]{1,6}|[a-z][a-z0-9]{1,31});/i.exec(src.slice(i, i + 40)) : null;
    if (src[i] === "\\" && i + 1 < src.length && PUNCT.test(src[i + 1]) && value[j] === src[i + 1]) {
      map[i + 1] = j;
      i += 2;
      j += 1;
    } else if (ent && value.startsWith(ent[0], j)) {
      i += 1; // left as written: take the '&' literally
      j += 1;
    } else if (ent && j < value.length) {
      for (let k = 1; k < ent[0].length; k++) map[i + k] = j;
      i += ent[0].length;
      j += value.codePointAt(j)! > 0xffff ? 2 : 1;
    } else if (src[i] === value[j]) {
      i += 1;
      j += 1;
    } else if (src[i] === " " || src[i] === "\t" || src[i] === ">") {
      i += 1; // indentation and blockquote markers dropped from continuation lines
    } else {
      return null;
    }
  }
  map[src.length] = j;
  return j === value.length ? map : null;
}

function pathNode(path: string, label: string, code: boolean): MdNode {
  return {
    type: "hangarPath",
    data: { hName: "span", hProperties: { dataHangarPath: path, dataHangarCode: code ? "1" : undefined } },
    children: [{ type: "text", value: label }],
  };
}

/** Split one text node into text + path nodes. Paths come from the markdown source when it lines
 *  up with the text, so `D:\work\_archive` keep the backslashes markdown ate. */
function splitText(node: MdNode, source: string): MdNode[] {
  const value = node.value ?? "";
  const s = node.position?.start.offset;
  const e = node.position?.end.offset;
  const raw = s != null && e != null && e <= source.length ? source.slice(s, e) : null;
  const map = raw != null && raw !== value ? alignSource(raw, value) : null;
  const text = map ? raw! : value;
  const hits = findLocalPaths(text);
  if (!hits.length) return [node];
  const at = (k: number) => (map ? map[k] : k);
  const out: MdNode[] = [];
  let last = 0;
  for (const h of hits) {
    const a = at(h.start);
    const b = at(h.end);
    if (a == null || b == null || a < last) continue;
    // A path holding an entity (&amp;) is shown and opened as parsed.
    const path = map && /&#?\w+;/.test(h.path) ? value.slice(a, b) : h.path;
    if (a > last) out.push({ type: "text", value: value.slice(last, a) });
    out.push(pathNode(path, path, false));
    last = b;
  }
  if (last < value.length) out.push({ type: "text", value: value.slice(last) });
  return out;
}

function walk(node: MdNode, source: string): void {
  if (!node.children || node.type === "link" || node.type === "linkReference") return;
  const out: MdNode[] = [];
  for (const child of node.children) {
    if (child.type === "text") {
      out.push(...splitText(child, source));
    } else if (child.type === "inlineCode") {
      const p = wholePath(child.value ?? "");
      out.push(p ? pathNode(p, p, true) : child);
    } else if (child.type === "code") {
      const p = wholePath(child.value ?? "");
      out.push(p ? { type: "paragraph", children: [pathNode(p, p, true)] } : child);
    } else {
      walk(child, source);
      out.push(child);
    }
  }
  node.children = out;
}

/** remark plugin: local paths in a message become chips (see components/PathChip.tsx). */
export function remarkLocalPaths() {
  return (tree: unknown, file: { value?: unknown } | undefined) => {
    const v = file?.value;
    walk(tree as MdNode, typeof v === "string" ? v : v == null ? "" : String(v));
  };
}
