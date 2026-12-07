// How attached files are written into a chat message (same block as the phone page's attachBlock).

/** The message as Claude gets it: the text, then one line per attached path. */
export function attachBlock(text: string, paths: string[]): string {
  const t = text.trim();
  if (!paths.length) return t;
  const block = "Attached files:\n" + paths.map((p) => `- ${p}`).join("\n");
  return t ? `${t}\n\n${block}` : block;
}

/** Last part of a Windows or POSIX path. */
export const baseName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

const IMAGE = /\.(png|jpe?g|gif|webp|bmp)$/i;
export const isImage = (p: string) => IMAGE.test(p);

const MARK = "Attached files:\n";

/** The reverse of attachBlock: what was typed, and the paths that were sent with it. */
export function splitAttached(message: string): { text: string; files: string[] } {
  const s = message.replace(/\s+$/, "");
  const at = s.lastIndexOf(MARK);
  if (at < 0 || (at > 0 && s[at - 1] !== "\n")) return { text: s, files: [] };
  const lines = s.slice(at + MARK.length).split("\n");
  if (!lines.every((l) => /^- \S/.test(l))) return { text: s, files: [] };
  return { text: s.slice(0, at).trim(), files: lines.map((l) => l.slice(2).trim()) };
}

/** A file's name as it was sent: Hangar's uploads get an 8-character id in front, which is left off. */
export const shownName = (p: string) => baseName(p).replace(/^[0-9a-f]{8}-(?=.)/, "");
