// Google Calendar on the Calendar page: setting it up with your own Google client, which calendars
// show, and Disconnect. Google's steps were checked against its help pages in January 2027:
// support.google.com/cloud/answer/15544987 (Personal mode) and /15549945 (Testing, 7 days).
import { ExternalLink, FileJson, Loader2, RefreshCw, X } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { api, errText } from "../lib/api";
import { gcal, useGcal } from "../lib/gcalSync";
import { useStore } from "../lib/store";

const btn = "px-3 h-8 rounded-lg text-[13px] hover:bg-raise border border-line inline-flex gap-1.5 items-center justify-center disabled:opacity-40";
const primary = "inline-flex items-center justify-center gap-1.5 rounded-lg bg-gold text-night px-3 h-8 text-[13px] font-semibold disabled:opacity-40";

const PERSONAL = "https://console.cloud.google.com/auth/overview/personal";
const AUTH = "https://console.cloud.google.com/auth";
const apiPage = (project: string) => `https://console.cloud.google.com/apis/library/calendar-json.googleapis.com${project ? `?project=${encodeURIComponent(project)}` : ""}`;

function Go({ to, children }: { to: string; children: ReactNode }) {
  return (
    <button type="button" className={btn} onClick={() => void api.openUrl(to).catch((e) => useStore.getState().toast(errText(e), "bad"))}>
      <ExternalLink size={13} /> {children}
    </button>
  );
}

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3">
      <span aria-hidden className="shrink-0 size-6 rounded-full bg-raise text-gold text-xs font-semibold grid place-items-center">{n}</span>
      <div className="min-w-0 flex-1 space-y-2">
        <h3 className="font-medium text-moon">{title}</h3>
        {children}
      </div>
    </li>
  );
}

export function GoogleCalendar({ close }: { close: () => void }) {
  const s = useGcal();
  const toast = useStore((st) => st.toast);
  const [busy, setBusy] = useState("");
  const [json, setJson] = useState("");
  const file = useRef<HTMLInputElement>(null);

  async function run(what: string, f: () => Promise<unknown>) {
    setBusy(what);
    try {
      await f();
    } catch (e) {
      toast(errText(e), "bad");
      await gcal.load().catch(() => {});
    } finally {
      setBusy("");
    }
  }
  const addClient = (text: string) => run("client", async () => {
    await gcal.client(text);
    setJson("");
  });
  const connect = () => run("connect", gcal.connect);
  const disconnect = (all: boolean) =>
    useStore.getState().set({
      confirm: {
        title: all ? "Remove the Google setup?" : "Disconnect Google Calendar?",
        body: all
          ? "The Google client saved here is removed. You would need its file again to connect."
          : "The sign-in and the copied events are removed from this PC, and Google is told to end the access. Your Google Calendar isn't changed. Anything else you connected with this same Google project is signed out too.",
        action: all ? "Remove it" : "Disconnect",
        danger: true,
        onYes: () => void run("disconnect", async () => {
          const note = await gcal.disconnect(all);
          toast(note || (all ? "Google setup removed." : "Google Calendar is disconnected."), note ? "info" : "ok");
        }),
      },
    });

  const waiting = busy === "connect" && (
    <p role="status" className="flex flex-wrap items-center gap-2 text-gold">
      <Loader2 size={14} className="animate-spin" /> Finish signing in in your browser, then come back.
      <button className={btn} onClick={() => void gcal.cancel()}>Cancel</button>
    </p>
  );

  return (
    <section aria-label="Google Calendar" className="mb-5 p-5 rounded-2xl border border-line bg-panel text-[13px] text-dim space-y-4">
      <div className="flex items-center gap-2">
        <h2 className="flex-1 text-base font-semibold text-moon">Google Calendar</h2>
        <button aria-label="Close Google Calendar" className="size-8 grid place-items-center rounded-lg hover:bg-raise" onClick={close}><X size={16} /></button>
      </div>

      {!s ? <p>Loading…</p> : s.broken ? (
        <>
          <p role="alert" className="text-bad">{s.error}</p>
          <div className="flex gap-2">
            <button className={btn} disabled={!!busy} onClick={() => void run("load", gcal.load)}>Try again</button>
            <button className={btn} disabled={!!busy} onClick={() => disconnect(true)}>Start over</button>
          </div>
        </>
      ) : s.connected ? (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <p className="flex-1 min-w-48">
              Connected to <span className="text-moon">{s.account || "your Google account"}</span>, read only.{" "}
              {s.synced ? `Updated ${new Date(s.synced).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}.` : "Not updated yet."}
            </p>
            {!s.again && (
              <button className={btn} disabled={!!busy} onClick={() => void run("sync", gcal.sync)}>
                <RefreshCw size={13} className={busy === "sync" ? "animate-spin" : ""} /> Refresh
              </button>
            )}
            <button className={s.again ? primary : btn} disabled={!!busy} onClick={() => void connect()}>Sign in again</button>
            <button className={btn} disabled={!!busy && busy !== "connect"} onClick={() => disconnect(false)}>Disconnect</button>
          </div>
          {waiting}
          {s.error && <p role="alert" className="text-warn">{s.error}</p>}
          {s.ends && !s.again && (
            <p>
              Google ends this sign-in on <span className="text-moon">{new Date(s.ends).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</span>. That usually means your
              Google app is still in Testing, where every sign-in lasts 7 days. Publish the app, or set up a Personal mode one, to stop that.
            </p>
          )}
          <fieldset>
            <legend className="mb-1.5 text-moon font-medium">Calendars to show</legend>
            <div className="flex flex-wrap gap-x-5 gap-y-1.5">
              {s.calendars.map((c) => (
                <label key={c.id} className="flex items-center gap-2">
                  <input type="checkbox" className="accent-gold" checked={c.on} disabled={!!busy}
                    onChange={(e) => {
                      const on = s.calendars.filter((o) => (o.id === c.id ? e.target.checked : o.on)).map((o) => o.id);
                      void run("set", async () => {
                        await gcal.set(on, s.alerts);
                        await gcal.sync();
                      });
                    }} />
                  {c.name}
                </label>
              ))}
            </div>
          </fieldset>
          <label className="flex items-center gap-2">
            <input type="checkbox" className="accent-gold" checked={s.alerts} disabled={!!busy}
              onChange={(e) => void run("set", () => gcal.set(s.calendars.filter((c) => c.on).map((c) => c.id), e.target.checked))} />
            Show Google's pop-up reminders in Hangar too
          </label>
          <p className="text-faint text-xs">Shows the last 2 months and the next 13, updated every 5 minutes. To change an event, open it in Google.</p>
        </>
      ) : (
        <>
          <p>
            See your Google events here, read only. Hangar has no Google app of its own, so you make a free one that only you use. It takes about 5 minutes, once. Your events go
            straight from Google to this PC.
          </p>
          {s.error && <p role="alert" className="text-warn">{s.error}</p>}
          <ol className="space-y-4">
            <Step n={1} title="Make your own Google client">
              <p>
                Open Google's Personal mode page with the account whose calendar you want. Keep “Create a new project”, set the application type to <b className="text-moon">Desktop app</b>,
                accept the terms, and press <b className="text-moon">Continue</b>. An app made this way works only for you, and its sign-ins don't end after 7 days like a test app's do.
              </p>
              <Go to={PERSONAL}>Open Personal mode</Go>
            </Step>
            <Step n={2} title="Download the file">
              <p>In “OAuth client created”, press <b className="text-moon">Download JSON</b> before you close it. Google shows the full secret only this once.</p>
            </Step>
            <Step n={3} title="Give the file to Hangar">
              {s.ready ? (
                <p className="text-live">
                  Added{s.project && <> (project <span className="font-mono text-xs">{s.project}</span>)</>}. <button className="text-dim underline hover:text-moon" disabled={!!busy} onClick={() => disconnect(true)}>Remove it</button>
                </p>
              ) : (
                <>
                  <input ref={file} type="file" accept=".json,application/json" className="hidden" aria-hidden tabIndex={-1}
                    onChange={(e) => {
                      const f = e.target.files?.[0];
                      e.target.value = "";
                      if (!f) return;
                      if (f.size > 65_536) return toast("That file is too big to be a Google client.", "bad");
                      void f.text().then(addClient);
                    }} />
                  <button className={btn} disabled={!!busy} onClick={() => file.current?.click()}><FileJson size={13} /> Pick the file</button>
                  <label className="block">
                    Or paste what is in it
                    <textarea value={json} onChange={(e) => setJson(e.target.value)} rows={2} spellCheck={false} autoComplete="off" placeholder='{"installed": …}'
                      className="mt-1 block w-full rounded-lg bg-night border border-line px-2.5 py-2 font-mono text-xs text-moon focus:outline-none focus:border-gold" />
                  </label>
                  <button className={btn} disabled={!!busy || !json.trim()} onClick={() => void addClient(json)}>Save</button>
                </>
              )}
              <p className="text-faint text-xs">It is encrypted for your Windows account. You can delete the downloaded file afterwards.</p>
            </Step>
            <Step n={4} title="Turn on the Calendar API">
              <p>On this page, check that the project at the top is the one from step 1, then press <b className="text-moon">Enable</b>.</p>
              <Go to={apiPage(s.project)}>Open the Calendar API page</Go>
            </Step>
            <Step n={5} title="Connect">
              <p>Your browser opens. Pick the same account and allow Hangar to see your calendars. It can't change anything.</p>
              {waiting || <button className={primary} disabled={!!busy || !s.ready} onClick={() => void connect()}>Connect</button>}
            </Step>
          </ol>
          <details className="border-t border-line pt-3">
            <summary className="cursor-pointer text-moon">Other way: an app for more than one Google account</summary>
            <div className="mt-2 space-y-2">
              <p>Personal mode only works for the account that made it. For other accounts, or a project you already have, do this instead of steps 1 and 2:</p>
              <ol className="list-decimal pl-5 space-y-1">
                <li>In Google Auth platform, press Get started. Fill in a name and your email, and pick <b className="text-moon">External</b>.</li>
                <li>Under Audience, add each account as a test user.</li>
                <li>Under Clients, press Create client, pick <b className="text-moon">Desktop app</b>, create it, and download the JSON.</li>
              </ol>
              <Go to={`${AUTH}/overview`}>Open Google Auth platform</Go>
              <p className="text-warn">
                While that app's status is Testing, Google ends every sign-in after 7 days and you have to sign in again each week. To stop that, press Publish app under Audience. Google then
                warns that it hasn't verified the app when you connect, which is normal for an app you made yourself.
              </p>
            </div>
          </details>
        </>
      )}
    </section>
  );
}
