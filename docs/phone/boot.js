// Hangar's phone link, the phone side. The QR code in Hangar (Settings > Phone remote > Away from
// home) opens this page with `#away=<ticket>`. The ticket names one PC and its link secret; it is
// kept on this phone only (localStorage) and never sent to this website: the part after # stays
// in the browser.
//
// This page runs iroh in the browser (pkg/, built from crates/phone-link), connects to the PC
// through a public relay that only passes encrypted data along, asks Hangar for its own phone
// page and shows it. From then on every request the phone page makes to "/..." goes over the
// same link instead of to this website.
import init, { Link } from "./pkg/phone_link.js";

const KEY = "hangar.phoneLink";
const $ = (id) => document.getElementById(id);

function say(text, busy) {
  $("msg").innerHTML = (busy ? '<span class="dot"></span>' : "") + text;
}

function readTicket() {
  const hash = location.hash.replace(/^#/, "");
  const params = new URLSearchParams(hash);
  const fresh = params.get("away");
  if (fresh) {
    try { localStorage.setItem(KEY, fresh); } catch {}
    params.delete("away");
    // Keep the rest (a pairing code) for Hangar's page; drop the ticket from the address bar.
    const rest = params.toString();
    history.replaceState(null, "", location.pathname + (rest ? "#" + rest : ""));
  }
  try { return localStorage.getItem(KEY) || ""; } catch { return fresh || ""; }
}

// A link typed or pasted here instead of scanned: an iPhone's Home Screen app has its own storage, so
// it can't see what Safari was given. Takes the whole link or only its ticket; returns what goes after #.
function pastedHash(text) {
  const t = text.trim();
  const params = new URLSearchParams(t.includes("#") ? t.slice(t.indexOf("#") + 1) : "away=" + t);
  try {
    const v = JSON.parse(atob((params.get("away") || "").replace(/-/g, "+").replace(/_/g, "/")));
    return v.i && v.s ? params.toString() : "";
  } catch { return ""; }
}

function toBytes(body) {
  if (body == null) return Promise.resolve(undefined);
  if (typeof body === "string") return Promise.resolve(new TextEncoder().encode(body));
  if (body instanceof Blob) return body.arrayBuffer().then((b) => new Uint8Array(b));
  if (body instanceof ArrayBuffer) return Promise.resolve(new Uint8Array(body));
  if (ArrayBuffer.isView(body)) return Promise.resolve(new Uint8Array(body.buffer, body.byteOffset, body.byteLength));
  if (body instanceof URLSearchParams) return Promise.resolve(new TextEncoder().encode(body.toString()));
  return Promise.reject(new TypeError("This kind of upload isn't supported over the phone link."));
}

// fetch() for one request over the link, giving back a normal Response with a streamed body.
async function linkFetch(link, path, init = {}) {
  const headers = [];
  new Headers(init.headers || {}).forEach((v, k) => headers.push([k, v]));
  const body = await toBytes(init.body);
  const reply = await link.request((init.method || "GET").toUpperCase(), path, headers, body);
  const signal = init.signal;
  const stream = new ReadableStream({
    async pull(ctl) {
      try {
        const c = await reply.chunk();
        if (c === undefined) ctl.close(); else ctl.enqueue(c);
      } catch (e) { ctl.error(e); }
    },
    cancel() { reply.cancel(); },
  });
  if (signal) signal.addEventListener("abort", () => reply.cancel(), { once: true });
  const h = new Headers();
  for (const [k, v] of JSON.parse(reply.headers || "[]")) { try { h.append(k, v); } catch {} }
  const noBody = reply.status === 204 || reply.status === 304;
  return new Response(noBody ? null : stream, { status: reply.status, headers: h });
}

function samePageUrl(input) {
  const url = typeof input === "string" ? input : input instanceof Request ? input.url : String(input);
  if (url.startsWith("/") && !url.startsWith("//")) return url;
  try {
    const u = new URL(url, location.href);
    if (u.origin === location.origin && !u.pathname.startsWith(location.pathname.replace(/[^/]*$/, ""))) return u.pathname + u.search;
  } catch {}
  return null;
}

// Hangar's page sets its address with "/..." (back to "/" after pairing, "/#chat=..." before a
// reload). Here that would leave this page's folder, so keep every such address inside it.
function patchHistory() {
  const base = location.pathname.replace(/[^/]*$/, "");
  for (const name of ["replaceState", "pushState"]) {
    const real = history[name].bind(history);
    history[name] = (state, title, url) => {
      if (typeof url === "string" && url.startsWith("/") && !url.startsWith("//")) {
        const i = url.indexOf("#");
        url = base + (i >= 0 ? url.slice(i) : "");
      }
      return real(state, title, url);
    };
  }
}

function patchFetch(link) {
  const real = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const path = samePageUrl(input);
    if (path === null) return real(input, init);
    if (input instanceof Request && !init) init = { method: input.method, headers: input.headers };
    return linkFetch(link, path, init);
  };
}

// Hangar's page refers to its own files by "/..." paths (icon, terminal scripts). Load each over
// the link (all at once) and point the page at a local copy. Copies are kept on the phone per
// version of Hangar's page, so later visits only load the page itself.
async function sha(text) {
  const d = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(d).slice(0, 8), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function localizeAssets(link, html) {
  const found = new Set();
  html.replace(/\s(?:src|href)="(\/(?!\/)[^"#]*)"/g, (m, p) => { found.add(p); return m; });
  found.delete("/manifest.webmanifest");
  const version = await sha(html);
  let cache = null;
  try { cache = await caches.open("hangar-page-files"); } catch {}
  const key = (p) => new URL("./_files" + p + "?v=" + version, location.href).href;
  const map = new Map([["/manifest.webmanifest", "./manifest.webmanifest"]]);
  await Promise.all([...found].map(async (p) => {
    try {
      let r = cache && (await cache.match(key(p)));
      if (!r) {
        r = await linkFetch(link, p);
        if (!r.ok) return;
        const blob = await r.blob();
        if (cache) cache.put(key(p), new Response(blob, { headers: { "content-type": r.headers.get("content-type") || "" } })).catch(() => {});
        map.set(p, URL.createObjectURL(blob));
        return;
      }
      map.set(p, URL.createObjectURL(await r.blob()));
    } catch {}
  }));
  // Drop copies from older versions of the page.
  if (cache) cache.keys().then((ks) => ks.forEach((k) => { if (!k.url.endsWith("?v=" + version)) cache.delete(k); })).catch(() => {});
  return html.replace(/(\s(?:src|href)=")(\/(?!\/)[^"#]*)"/g, (m, a, p) => (map.has(p) ? a + map.get(p) + '"' : m));
}

async function start() {
  $("again").hidden = $("paste").hidden = true;
  const ticket = readTicket();
  if (!ticket) {
    $("title").textContent = "Scan the QR code";
    say("In Hangar on your PC, open Settings > Phone remote > Away from home and scan the QR code with this phone's camera.");
    $("paste").hidden = false;
    return;
  }
  say("Connecting to your PC…", true);
  let link;
  try {
    await init();
    link = await Link.connect(ticket);
    $("title").textContent = link.name || "Hangar";
    say("Loading…", true);
    const page = await linkFetch(link, "/");
    if (page.status === 403) throw new Error((await page.json().catch(() => ({}))).error || "This phone link was reset on the PC. Scan its QR code again.");
    if (!page.ok) throw new Error("Hangar answered " + page.status + ". Is Phone remote switched on?");
    const html = await localizeAssets(link, await page.text());
    window.__phoneLink = { name: link.name };
    patchFetch(link);
    patchHistory();
    document.open();
    document.write(html);
    document.close();
  } catch (e) {
    $("title").textContent = "Can't reach your PC";
    say(String((e && e.message) || e) + "<br><br>Check that the PC is on, Hangar is open, and Phone remote with Away from home is switched on.");
    $("again").hidden = false;
    // A Home Screen app keeps its own link, and a camera can't give it a new one: it can be pasted.
    $("paste").hidden = false;
  }
}

$("again").onclick = start;
$("paste").onsubmit = (e) => {
  e.preventDefault();
  const hash = pastedHash($("link").value);
  if (!hash) return say("That isn't a link from Hangar. Copy it again in Safari: Hangar's PC tab, Alerts on this phone.");
  history.replaceState(null, "", location.pathname + "#" + hash);
  $("paste").hidden = true;
  $("link").value = "";
  $("title").textContent = "Hangar";
  start();
};
start();
