#!/usr/bin/env node
// Counts the tokens this machine's Claude Code sessions used since a point in time, for Hangar's
// usage panel. Reads only the transcripts Claude Code keeps (~/.claude/projects/**/*.jsonl, and
// ~/.claude/chat-archive, where Hangar moves a chat marked Done): the `usage` numbers on each
// reply. No credentials, no network. Hangar runs it with node. It has no dependencies and prints one line:
//   HANGARUSAGE {"host":..., "since":..., "output":..., ...}
//
//   node claude-usage-scan.mjs --since <epoch seconds> [--root <folder>]... [--buckets-since <epoch seconds>]
// `weight` is what the tokens would cost at Claude's list prices, in dollars, so use on different
// models and kinds of token can be added up. With --buckets-since, `buckets` holds that cost per
// model family per 10 minutes from that time on (it may reach further back than --since):
//   {"fable": {"<start epoch seconds>": dollars, ...}, "opus": {...}}
// `families` is the window's cost per model family: {"fable": dollars, "opus": dollars}.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const arg = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : '';
};
const argAll = (name) => args.flatMap((a, i) => (a === name && args[i + 1] ? [args[i + 1]] : []));
const since = Number(arg('--since')) || Math.floor(Date.now() / 1000) - 7 * 86400;
const bucketsSince = Number(arg('--buckets-since')) || 0;
const floor = bucketsSince ? Math.min(since, bucketsSince) : since;
const BUCKET_SECS = 600;
const given = argAll('--root');
const roots = given.length ? given : [path.join(os.homedir(), '.claude', 'projects'), path.join(os.homedir(), '.claude', 'chat-archive')];

/** Every transcript changed since the start of the window (subagent files sit in subfolders). */
function transcripts(dir, out = []) {
  let entries = [];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) transcripts(p, out);
    else if (e.name.endsWith('.jsonl')) {
      try {
        if (fs.statSync(p).mtimeMs / 1000 >= floor) out.push(p);
      } catch {}
    }
  }
  return out;
}

const blank = () => ({ messages: 0, input: 0, output: 0, cache_write: 0, cache_read: 0, weight: 0 });
// List prices in dollars per million tokens: [input, output, cache read], first match wins. A
// cache write costs 1.25x input when kept 5 minutes and 2x when kept an hour. The old ladder
// (Haiku 1, Sonnet 3, the big models 5, a cache read 0.1x input) counted Fable like Opus and a
// cache read 2.5x too high, which put the "this PC" split far off (found 2026-12-04).
// Where a cache-read price isn't known here it is taken as 0.1x input.
const PRICES = [
  [/haiku-5/i, [0.1, 0.5, 0.01]],
  [/haiku/i, [1, 5, 0.1]],
  [/sonnet-5-5/i, [2, 10, 0.1]],
  [/sonnet-5/i, [2, 10, 0.2]],
  [/sonnet/i, [3, 15, 0.3]],
  [/opus-5-5/i, [4, 20, 0.2]],
  [/opus/i, [5, 25, 0.5]],
  [/(fable|mythos)-5-2/i, [8, 40, 0.2]],
  [/./, [10, 50, 1]],
];
/** The model family a reply counts under; a model this script doesn't know counts as the top one. */
export const family = (model) => (/haiku/i.test(model) ? 'haiku' : /sonnet/i.test(model) ? 'sonnet' : /opus/i.test(model) ? 'opus' : 'fable');
/** Dollars at list price for one reply's `usage`. */
export function weigh(model, u) {
  const [inp, out, read] = PRICES.find(([re]) => re.test(model))[1];
  const written = u.cache_creation_input_tokens || 0;
  // Older transcripts don't say how long a cache write is kept: count those as 5 minutes.
  const hour = Math.min(written, (u.cache_creation && u.cache_creation.ephemeral_1h_input_tokens) || 0);
  return ((u.input_tokens || 0) * inp + (u.output_tokens || 0) * out + (u.cache_read_input_tokens || 0) * read + (written - hour) * 1.25 * inp + hour * 2 * inp) / 1e6;
}
const buckets = {};
const families = {};
const total = blank();
const models = {};
const sessions = new Set();
// A resumed chat copies its earlier replies into the new file: count each reply once.
const seen = new Set();
let last = 0;

async function scan(file) {
  const rl = readline.createInterface({ input: fs.createReadStream(file, { encoding: 'utf8' }), crlfDelay: Infinity });
  for await (const line of rl) {
    if (!line.includes('"usage"') || !line.includes('"assistant"')) continue;
    let d;
    try {
      d = JSON.parse(line);
    } catch {
      continue;
    }
    const m = d && d.message;
    const u = m && m.usage;
    if (d.type !== 'assistant' || !u || !m.model || m.model === '<synthetic>') continue;
    const at = Date.parse(d.timestamp) / 1000;
    if (!(at >= floor)) continue;
    const key = m.id || d.uuid;
    if (!key || seen.has(key)) continue;
    seen.add(key);
    const w = weigh(m.model, u);
    if (bucketsSince && at >= bucketsSince) {
      const b = Math.floor(at / BUCKET_SECS) * BUCKET_SECS;
      const row = (buckets[family(m.model)] ||= {});
      row[b] = (row[b] || 0) + w;
    }
    if (at < since) continue;
    families[family(m.model)] = (families[family(m.model)] || 0) + w;
    const row = (models[m.model] ||= blank());
    for (const t of [total, row]) {
      t.messages += 1;
      t.input += u.input_tokens || 0;
      t.output += u.output_tokens || 0;
      t.cache_write += u.cache_creation_input_tokens || 0;
      t.cache_read += u.cache_read_input_tokens || 0;
      t.weight += w;
    }
    if (d.sessionId) sessions.add(d.sessionId);
    if (at > last) last = at;
  }
}

// Runs as the scan (from a file, or piped to node as Hangar does); a test that imports this file
// only wants weigh() and family().
let self = '';
try {
  self = fileURLToPath(import.meta.url).toLowerCase();
} catch {}
const direct = process.argv[1] === '-' || (!!process.argv[1] && path.resolve(process.argv[1]).toLowerCase() === self);
const files = direct ? roots.flatMap((r) => transcripts(r)) : [];
for (const f of files) {
  try {
    await scan(f);
  } catch {}
}
// The five busiest models keep the line short (callers may keep only the end of the output).
const cents = (v) => Math.round(v * 100) / 100;
const tidy = (t) => ({ ...t, weight: cents(t.weight) });
const top = Object.fromEntries(
  Object.entries(models)
    .sort((a, b) => b[1].weight - a[1].weight)
    .slice(0, 5)
    .map(([k, t]) => [k, tidy(t)]),
);
// Buckets keep four decimals: a small model's ten minutes can cost less than a cent.
const perFamily = Object.fromEntries(Object.entries(buckets).map(([fam, row]) => [fam, Object.fromEntries(Object.entries(row).map(([k, v]) => [k, Math.round(v * 1e4) / 1e4]))]));
if (direct) {
  process.stdout.write(
    'HANGARUSAGE ' + JSON.stringify({ host: os.hostname(), platform: process.platform, since, files: files.length, sessions: sessions.size, last_at: Math.floor(last), ...tidy(total), families: Object.fromEntries(Object.entries(families).map(([k, v]) => [k, Math.round(v * 1e4) / 1e4])), models: top, ...(bucketsSince ? { buckets: perFamily } : {}) }) + '\n',
  );
}
