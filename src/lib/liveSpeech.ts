// Speech for a reply that is still being written: hands over each sentence as soon as it is complete,
// so the voice starts with the first one instead of waiting for the last.
import { ABBREV, PAUSE, speechScript, type Line } from "./speechScript.ts";

/** What is never said: a model's thinking and code, also while they are still open. */
const quiet = (text: string) => text.replace(/<think>[\s\S]*?(?:<\/think>|$)/g, "").replace(/```[\s\S]*?(?:```|$)/g, "\n");

/** Where the last complete sentence or line ends, from `from` on. */
function lastEnd(text: string, from: number): number {
  let end = from;
  for (const m of text.slice(from).matchAll(/[.!?]+["')*_]*\s+|\n+/g)) {
    const at = from + m.index;
    const line = text.slice(Math.max(from, text.lastIndexOf("\n", at - 1) + 1), at);
    // "Dr. Who", "J. Smith", "1. First step": a full stop that ends nothing.
    if (m[0].trimEnd() === "." && (ABBREV.test(line) || /(?:^|[\s(])[A-Z]$/.test(line) || /^\s*\d{1,3}$/.test(line))) continue;
    end = at + m[0].length;
  }
  return end;
}

/** Call it with the whole reply so far every time it grows: gives the lines that are new and complete.
 *  `done` takes whatever is left. */
export function sentenceFeed(): (soFar: string, done?: boolean) => Line[] {
  let at = 0;
  return (soFar, done = false) => {
    const text = quiet(soFar);
    const end = done ? text.length : lastEnd(text, at);
    if (end <= at) return [];
    const lines = speechScript(text.slice(at, end));
    at = end;
    const last = lines.at(-1);
    if (last && !done) last.pause = PAUSE.sentence;
    return lines;
  };
}
