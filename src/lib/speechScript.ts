// Speech script: turns a markdown reply into lines a voice can perform.
//
// A voice model takes its rhythm and inflection from punctuation and from where a piece of text
// starts and stops. Flattening a reply into one run of words loses all of that: headings, list
// items and table rows carry no full stop, so they are read as one breathless sentence. This
// module keeps the structure instead: every heading, list item, table row and paragraph becomes
// its own sentence, is cut only at real sentence ends, and carries the silence that follows it.
// Symbols, paths, units and shorthand are rewritten into the words a person would say.

export interface Line {
  /** What to say. Whole sentences, ending in punctuation. */
  text: string;
  /** Silence after it, in milliseconds. */
  pause: number;
}

/** Silence after each kind of boundary (ms, at speed 1). */
export const PAUSE = { sentence: 240, item: 300, paragraph: 520, afterHeading: 420, beforeHeading: 700, rule: 800 };

const ORDINALS = ["First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh", "Eighth", "Ninth", "Tenth"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MAX_TABLE_ROWS = 12;

// Number + unit, said in full. [singular, plural]
const UNITS: Record<string, [string, string]> = {
  KB: ["kilobyte", "kilobytes"], MB: ["megabyte", "megabytes"], GB: ["gigabyte", "gigabytes"], TB: ["terabyte", "terabytes"],
  ms: ["millisecond", "milliseconds"], s: ["second", "seconds"], sec: ["second", "seconds"], min: ["minute", "minutes"],
  h: ["hour", "hours"], hr: ["hour", "hours"], px: ["pixel", "pixels"], fps: ["frame per second", "frames per second"],
  Hz: ["hertz", "hertz"], kHz: ["kilohertz", "kilohertz"], MHz: ["megahertz", "megahertz"], GHz: ["gigahertz", "gigahertz"],
  kbps: ["kilobit per second", "kilobits per second"], Mbps: ["megabit per second", "megabits per second"],
  km: ["kilometer", "kilometers"], kg: ["kilogram", "kilograms"], W: ["watt", "watts"],
};
const UNIT_RE = new RegExp(`(\\d(?:[\\d,]*\\d)?(?:\\.\\d+)?)\\s?(${Object.keys(UNITS).sort((a, b) => b.length - a.length).join("|")})(?![A-Za-z0-9])`, "g");

// Shorthand that ends in a full stop but does not end a sentence.
export const ABBREV = /(?:^|[\s(])(?:Mr|Mrs|Ms|Dr|St|No|Fig|approx|est|incl|max|min|ver|vol)$/i;

/** Says one inline code span the way a person would, or stands in for it when it can't be said. */
function sayCode(code: string): string {
  let c = code.trim().replace(/\(\)$/, "");
  if (!c) return " ";
  if (c.length > 48 || /[{}();=<>|$\n]/.test(c)) return " the code shown ";
  c = c.replace(/(^|\s)--?(?=[A-Za-z])/g, "$1"); // command flags: --no-bundle -> no-bundle
  return ` ${c} `;
}

function isoDate(_: string, y: string, m: string, d: string): string {
  const month = MONTHS[Number(m) - 1];
  return month ? `${month} ${Number(d)}, ${y}` : `${y} ${m} ${d}`;
}

/** A port or other four-digit code reads best as two pairs: 5173 -> "51 73". */
function pairs(n: string): string {
  return n.length === 4 && !n.endsWith("00") && n[2] !== "0" ? `${n.slice(0, 2)} ${n.slice(2)}` : n;
}

/** A path said as its last part, keeping the punctuation that followed it. */
function lastPart(path: string, fallback: string): string {
  const end = path.match(/[.,;:]+$/)?.[0] ?? "";
  const name = path.replace(/[\\/.,;:]+$/, "").split(/[\\/]/).pop() || fallback;
  return ` ${name}${end} `;
}

/** Rewrites one run of inline markdown into plain words: no markup, symbols spoken, shorthand expanded. */
export function sayable(md: string): string {
  return (
    md
      .replace(/\[\[(open|start):[a-z0-9-]+\]\]/g, " ")
      .replace(/<\/?[a-z][^>]*>/gi, " ") // stray html tags
      .replace(/`([^`]*)`/g, (_, c: string) => sayCode(c))
      .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/https?:\/\/\S+/g, " a link ")
      // Addresses, ports
      .replace(/\b(?:127\.0\.0\.1|localhost|0\.0\.0\.0):(\d{2,5})\b/g, (_, p: string) => `port ${pairs(p)}`)
      .replace(/\b(?:\d{1,3}\.){3}\d{1,3}(?::(\d{2,5}))?\b/g, (_, p?: string) => (p ? `a network address, port ${pairs(p)}` : "a network address"))
      .replace(/(^|[\s(])(?:port\s+|:)(\d{4,5})\b/gi, (_, a: string, p: string) => `${a}port ${pairs(p)}`)
      // Paths: say the last part only
      .replace(/[A-Za-z]:[\\/][^\s"'<>|*?]*/g, (p) => lastPart(p, "that folder"))
      .replace(/(?:^|(?<=[\s("']))~?[\\/]?(?:[\w.@-]+[\\/]){2,}[\w.@-]*/g, (p) => lastPart(p, ""))
      // Dates, versions, ranges
      .replace(/\b(\d{4})-(\d{2})-(\d{2})\b/g, isoDate)
      .replace(/\bv(\d+(?:\.\d+)+)\b/g, "version $1")
      .replace(/\b\d+(?:\.\d+){2,}\b/g, (v) => v.split(".").join(" point "))
      .replace(/(\d)\s?[-–]\s?(\d+(?:\.\d+)?)(?![\d-])(?=\s?(?:%|[A-Za-z]|$|[\s.,;:)]))/g, "$1 to $2")
      .replace(UNIT_RE, (_, n: string, u: string) => `${n} ${UNITS[u][n === "1" ? 0 : 1]}`)
      .replace(/(\d)x\b/g, "$1 times")
      .replace(/(\d)\s?[×]\s?(\d)/g, "$1 by $2")
      // Shorthand
      .replace(/\be\.g\.,?/gi, "for example,")
      .replace(/\bi\.e\.,?/gi, "that is,")
      .replace(/\betc\.(?=\s+[a-z(]|\)|,)/g, "and so on")
      .replace(/\betc\./g, "and so on.")
      .replace(/\bvs\.?(?=\s)/gi, "versus")
      .replace(/\bw\/o\b/gi, "without")
      .replace(/\bw\/(?=\s?\w)/gi, "with ")
      .replace(/\bapprox\.(?=\s)/gi, "approximately")
      // Symbols
      .replace(/\s*(?:->|=>|→|⇒|➜)\s*/g, " to ")
      .replace(/\s*(?:<-|←)\s*/g, " from ")
      .replace(/\s*(?:>=|≥)\s*/g, " at least ")
      .replace(/\s*(?:<=|≤)\s*/g, " at most ")
      .replace(/\s*(?:!=|≠)\s*/g, " is not ")
      .replace(/(^|[\s(])[~≈]\s?(?=\d)/g, "$1about ")
      .replace(/(^|[\s(])>\s?(?=\d)/g, "$1more than ")
      .replace(/(^|[\s(])<\s?(?=\d)/g, "$1less than ")
      .replace(/(\d%?)\s?\+(?=[\s.,;:)]|$)/g, "$1 or more")
      .replace(/\s\+\s/g, " plus ")
      .replace(/(\w)\+(?=\w)/g, "$1 plus ")
      .replace(/\s=\s/g, " equals ")
      .replace(/\s?&\s?/g, " and ")
      .replace(/#(?=\d)/g, "number ")
      .replace(/(?<=\w)@(?=\w)/g, " at ")
      .replace(/([A-Za-z])\/(?=[A-Za-z])/g, "$1 slash ")
      .replace(/\s*[—–]\s*|\s+-{1,2}\s+/g, ", ")
      .replace(/…/g, "...")
      .replace(/[“”]/g, '"')
      .replace(/[‘’]/g, "'")
      // Names: file.ext and site.com say their dot; snake_case and camelCase become words
      .replace(/(?<=[A-Za-z0-9])\.(?=[a-z][a-z0-9]{1,4}(?![A-Za-z0-9]))/g, " dot ")
      .replace(/(?<=[A-Za-z0-9])_(?=[A-Za-z0-9])/g, " ")
      .replace(/(?<=[a-z])(?=[A-Z])(?![A-Z](?![A-Za-z]))/g, " ") // not WoW
      // Whatever markup is left
      .replace(/\p{Extended_Pictographic}|️|‍/gu, "")
      .replace(/[*_~`|#\\^<>[\]{}]/g, " ")
      .replace(/\s+([.,;:!?])/g, "$1")
      .replace(/([,;:])(?:\s*[,;:])+/g, "$1")
      .replace(/\(\s*\)/g, " ")
      .replace(/\s+/g, " ")
      .trim()
  );
}

/** Ends a line the way a sentence ends, so the voice drops and stops instead of running on. */
function close(text: string): string {
  const t = text.trim().replace(/[,;]+$/, "");
  if (!t) return "";
  return /[.!?:]["')]*$/.test(t) ? t : `${t}.`;
}

/** Cuts text at real sentence ends: not inside 3.5, hangar.exe, or after "Dr." */
export function sentences(text: string): string[] {
  const out: string[] = [];
  const re = /[.!?]+["')]*\s+(?=["'(]?[A-Z0-9])/g;
  let from = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    const head = text.slice(from, m.index);
    if (m[0].trimEnd() === "." && (ABBREV.test(head) || /(?:^|[\s(])[A-Z]$/.test(head))) continue;
    out.push(text.slice(from, m.index + m[0].length).trim());
    from = m.index + m[0].length;
  }
  const tail = text.slice(from).trim();
  if (tail) out.push(tail);
  return out;
}

/** Splits one over-long sentence at the clause break nearest its middle. */
function halve(s: string, size: number): string[] {
  if (s.length <= size * 1.6) return [s];
  const mid = s.length / 2;
  let best = -1;
  for (const m of s.matchAll(/[,;:]\s/g)) {
    if (best < 0 || Math.abs(m.index + 1 - mid) < Math.abs(best - mid)) best = m.index + 1;
  }
  if (best < 0) return [s];
  return [...halve(s.slice(0, best).trim(), size), ...halve(s.slice(best).trim(), size)];
}

/** Packs a block's sentences into pieces of about `size` characters, never cutting a sentence. */
function pieces(text: string, size: number): string[] {
  const out: string[] = [];
  let cur = "";
  for (const s of sentences(text).flatMap((x) => halve(x, size))) {
    if (cur && cur.length + s.length + 1 > size) {
      out.push(cur);
      cur = "";
    }
    cur = cur ? `${cur} ${s}` : s;
  }
  if (cur) out.push(cur);
  return out;
}

type Block =
  | { kind: "heading" | "para" | "item"; text: string }
  | { kind: "rule" }
  | { kind: "table"; rows: string[][] };

function cells(row: string): string[] {
  return row.trim().replace(/^\||\|$/g, "").split("|").map((c) => c.trim());
}

/** Reads the markdown line by line into headings, paragraphs, list items, tables and rules. */
function blocks(md: string): Block[] {
  const out: Block[] = [];
  let open: { kind: "para" | "item"; text: string } | null = null;
  let table: string[][] | null = null;
  let count = 0; // position in the current numbered list
  const shut = () => {
    open = null;
    table = null;
  };
  for (const raw of md.replace(/```[\s\S]*?(?:```|$)/g, "\n\n").split(/\r?\n/)) {
    const line = raw.replace(/^\s*(?:>\s?)+/, ""); // quoted text reads as plain text
    const t = line.trim();
    if (!t) {
      shut();
      continue;
    }
    if (/^(?:[-*_]\s*){3,}$/.test(t)) {
      shut();
      out.push({ kind: "rule" });
      continue;
    }
    const heading = t.match(/^#{1,6}\s+(.*)$/) ?? t.match(/^\*\*([^*]+)\*\*:?$/) ?? t.match(/^__([^_]+)__:?$/);
    if (heading) {
      shut();
      count = 0;
      out.push({ kind: "heading", text: heading[1].replace(/\s*#+\s*$/, "").replace(/:$/, "") });
      continue;
    }
    if (t.startsWith("|") && t.includes("|", 1)) {
      if (!table) {
        shut();
        table = [];
        out.push({ kind: "table", rows: table });
      }
      if (!/^[\s|:-]+$/.test(t)) table.push(cells(t));
      continue;
    }
    const bullet = line.match(/^(\s*)[-*+•]\s+(.*)$/);
    const numbered = line.match(/^(\s*)(\d{1,3})[.)]\s+(.*)$/);
    if (bullet || numbered) {
      shut();
      let text = (bullet ? bullet[2] : numbered![3]).trim();
      const box = text.match(/^\[( |x|X)\]\s*(.*)$/);
      if (box) text = `${box[1] === " " ? "To do" : "Done"}: ${box[2]}`;
      if (numbered && !numbered[1]) {
        count = Number(numbered[2]) === count + 1 ? count + 1 : Number(numbered[2]);
        text = `${ORDINALS[count - 1] ?? `Number ${count}`}: ${text}`;
      } else if (bullet && !bullet[1]) {
        count = 0;
      }
      open = { kind: "item", text };
      out.push(open);
      continue;
    }
    if (open) {
      (open as { text: string }).text += ` ${t}`; // a wrapped line continues what came before
      continue;
    }
    count = 0;
    open = { kind: "para", text: t };
    out.push(open);
  }
  return out;
}

/**
 * A table row as speech: the first cell names the row and the second describes it; any further
 * cells are said with their column name, since by then the listener has lost count.
 */
function sayRow(row: string[], header: string[] | null): string {
  const said = row
    .map((c) => sayable(c).replace(/[.:]$/, ""))
    .map((c, i) => (i > 1 && c && header?.[i] ? `${sayable(header[i])}: ${c}` : c));
  const [first, ...rest] = said.filter(Boolean);
  if (!first) return "";
  return rest.length ? `${first}: ${rest.join(". ")}` : first;
}

/**
 * Builds the script for a reply.
 * `size` is roughly how many characters go to the voice at once: small enough that speech starts
 * quickly, large enough that the model hears a whole thought.
 */
export function speechScript(md: string, opts: { size?: number; max?: number } = {}): Line[] {
  const size = opts.size ?? 260;
  const max = opts.max ?? 100_000;
  const out: Line[] = [];
  let total = 0;
  const say = (text: string, pause: number) => {
    const t = close(text);
    if (!t || !/[A-Za-z0-9]/.test(t) || total >= max) return;
    const ps = pieces(t, size);
    ps.forEach((p, i) => {
      out.push({ text: p, pause: i === ps.length - 1 ? pause : PAUSE.sentence });
      total += p.length;
    });
  };
  const stretch = (ms: number) => {
    const last = out[out.length - 1];
    if (last) last.pause = Math.max(last.pause, ms);
  };
  for (const b of blocks(md)) {
    if (b.kind === "rule") stretch(PAUSE.rule);
    else if (b.kind === "heading") {
      stretch(PAUSE.beforeHeading);
      say(sayable(b.text), PAUSE.afterHeading);
    } else if (b.kind === "table") {
      stretch(PAUSE.paragraph);
      const header = b.rows.length > 1 ? b.rows[0] : null;
      const rows = header ? b.rows.slice(1) : b.rows;
      for (const r of rows.slice(0, MAX_TABLE_ROWS)) say(sayRow(r, header), PAUSE.item);
      if (rows.length > MAX_TABLE_ROWS) say(`Plus ${rows.length - MAX_TABLE_ROWS} more rows`, PAUSE.item);
      stretch(PAUSE.paragraph);
    } else if (b.kind === "item") say(sayable(b.text), PAUSE.item);
    else say(sayable(b.text), PAUSE.paragraph);
  }
  if (out.length) out[out.length - 1].pause = 0;
  return out;
}

/**
 * Joins neighbouring lines into pieces of about `size` characters, for slow voices where every
 * request costs seconds. The words and punctuation stay; only the pause between joined lines goes.
 */
export function packed(lines: Line[], size = 300): Line[] {
  const out: Line[] = [];
  for (const l of lines) {
    const last = out[out.length - 1];
    if (last && last.text.length + l.text.length + 1 <= size && last.pause < PAUSE.beforeHeading) {
      last.text = `${last.text} ${l.text}`;
      last.pause = l.pause;
    } else out.push({ ...l });
  }
  return out;
}
