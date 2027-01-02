// Shows Hangar's alerts on this phone and opens the chat when one is tapped. Registered only when alerts
// are turned on (Hangar's page, PC tab). The PC encrypts each alert for this browser
// (src-tauri/src/push.rs). This file never touches the page's own requests.

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("push", (e) => {
  let a = {};
  try { a = e.data.json(); } catch {}
  const who = a.who === "Codex" ? "Codex" : "Claude";
  const title = a.kind === "test" ? "Alerts work" : a.kind === "waiting" ? who + " needs you" : a.kind === "done" ? who + " finished" : "Hangar";
  const body = a.kind === "test" ? "You get one like this when a chat finishes or needs you." : typeof a.name === "string" && a.name ? a.name : "Tap to open the chat.";
  const chat = typeof a.chat === "string" ? a.chat : "";
  // One per chat: a newer alert takes the place of the older one. Browsers require that each is shown.
  e.waitUntil(self.registration.showNotification(title, { body, icon: "./icon.png", badge: "./icon.png", tag: chat || "hangar", renotify: true, data: { chat } }));
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const chat = e.notification.data && e.notification.data.chat;
  const hash = chat ? "#chat=" + encodeURIComponent(chat) : "";
  e.waitUntil((async () => {
    const open = (await self.clients.matchAll({ type: "window", includeUncontrolled: true })).find((c) => c.url.startsWith(self.registration.scope));
    if (!open) return self.clients.openWindow("./" + hash);
    await open.focus().catch(() => {});
    if (hash) open.postMessage({ open: hash });
  })());
});
