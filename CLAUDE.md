# CLAUDE.md: setting up and working on Hangar

Hangar is a Tauri 2 desktop app (Rust backend in `src-tauri/`, React 19 + Tailwind 4 frontend in `src/`) that launches and watches the user's local tools. It runs on Windows only.

## When the user asks you to set up Hangar

Work through these in order. Ask before installing software or editing anything outside this folder, and say what you're about to change.

1. **Check the prerequisites:** `node --version` (22.18+), `cargo --version` (stable, MSVC target), `python --version` (3.10+, optional), and for the Chats panel `claude agents --help` (Claude Code installed with its native installer, so `claude.exe` is on PATH; an npm install won't work). The Rust build also needs the Visual Studio Build Tools "Desktop development with C++" workload. If something is missing, tell the user what to install and where to get it (nodejs.org, rustup.rs, python.org); don't install silently.
2. **Install and build:** `npm install`, then `npm run tauri build -- --no-bundle`. The first Rust build takes several minutes. The app is `src-tauri\target\release\hangar.exe`.
3. **Build the user's tool list** in `registry/tools.json`. It is copied from `registry/tools.example.json` on first run; you can also create it yourself from the example.
   - Ask the user which tools they use. Also look for common ones: Ollama (`%LOCALAPPDATA%\Programs\Ollama`), LM Studio, ComfyUI, Stable Diffusion WebUI / Forge, Open WebUI, koboldcpp, and any local web apps they run. `netstat -ano -p tcp | findstr LISTENING` shows what is already serving.
   - For each tool, fill in `id`, `name`, `theme`, `kind`, `url`/`port`/`health`, and a `start` command that you have checked actually works. The field reference is in README.md.
   - Prefer `%USERPROFILE%`, `%LOCALAPPDATA%` and `{hangar}` in paths over hard-coded user folders.
   - Every `theme` must exist in `themes`. Theme `icon` values: `ai`, `image`, `video`, `voice`, `music`, `code`, `utility`, `art`, `games`, `content`, `school`, `money`, `sparkles`.
   - Remove the example entries the user doesn't have. Keep the ids `ollama`, `lmstudio`, `koboldcpp`, `kokoro` and `hangar-stt` for those tools: the assistant and voice features look them up by id.
   - Model jobs live in `registry/model-roles.json` (copied from the example). The defaults suit about 24 GB of VRAM; on a smaller GPU, put smaller installed models first.
4. **Optional extras.** Offer each one; do it only when the user says yes.
   - *Speech-to-text for the assistant's mic:* `pip install faster-whisper fastapi uvicorn python-multipart`. The `hangar-stt` tool starts it on demand. The voice hotkey also needs `pip install numpy sounddevice`.
   - *Chimes, the bell and Windows notifications:* back up `%USERPROFILE%\.claude\settings.json`, then add the `Stop` and `Notification` hooks shown in README.md (use the full path of `pythonw.exe` if it isn't on PATH), and run `powershell -ExecutionPolicy Bypass -File hooks\register.ps1` once.
   - *Claude usage meter:* set the status line to `node <hangar>\tools\claude-usage-statusline.mjs` with `"refreshInterval": 60`. If the user already has a status line, ask before replacing it.
   - *Read-aloud voices:* Kokoro-FastAPI on port 8880 (`docker run -p 8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest`), or set `HANGAR_TTS_URL`.
   - *Projects page:* write `registry/projects.json` (shape in `projects.example.json`) with the user's project folders.
5. **Start Hangar** and check that the tools show the right status. Fix any tool whose status or start command is wrong.

## Rules for this repo

- `registry/tools.json`, `registry/projects.json` and `registry/model-roles.json` are the user's own and are gitignored (the `*.example.json` files are the committed defaults). Never commit them, and never put a real user name, home folder path, address or private hostname in a committed file. Use `%VARIABLE%` and `{hangar}` in examples.
- The phone remote's server answers the home network only. Away from home it is reached only through the phone link (`crates/crew/src/phone.rs` + `crates/phone-link` + `docs/phone`): opt-in, gated by the link secret from the QR code and still by the phone's pairing token. Don't add other tunnels or open ports. Crew is the separate, opt-in feature for working with other people, only after both checked the security code.
- A view-only phone (`VIEW_ONLY_READS` in `remote.rs`) may only ask for what is on that list; every other route is refused by default. Put a route there only if it changes nothing on the PC. `a_view_only_phone_changes_nothing_on_any_route` walks all routes.
- Crew usage sharing is off per friend until the user turns it on, and carries numbers only (`crates/crew/src/usage.rs` cleans what arrives). Keep it that way.
- The Crew room beside a shared chat (`crates/crew/src/talk.rs`, `src/components/CrewRoom.tsx`) is people only: never feed it to Claude automatically. A room message reaches Claude only through *Give to Claude*, which fills the message box (and a guest's message still goes through the owner's approval).
- Crew never lets a guest message reach a chat that runs without permission prompts unless the chat's owner approves it. Keep it that way.
- A message that was typed into a chat but not seen to arrive is *unconfirmed*, never *failed* (`chats::unconfirmed`, `crew::Unconfirmed`, `src/lib/outbox.ts`): look for it in the transcript before it can be sent again, never resend it by itself, and never type into a terminal without `send_blocking`'s checks.
- A guest's message can wait minutes for its turn. Whatever allows it (auto-accept, prompts on, not taken back) is checked again right before it is typed (`Host::chat_send_if`), nothing is typed behind an unconfirmed one, and nothing goes into a terminal someone is writing in (`pty::Keys`).
- Linked assistants (`crates/crew/src/partner.rs`, `outbox.rs`, `src/components/CrewPartner.tsx`) are off until the chat's owner turns on "Let people in my shared chats bring their own assistant". Keep all of these: a message from the guest's Claude takes exactly the path a guest's own message takes (`suggest_from`: approval, per-person auto-accept, never straight into a chat without permission prompts); a guest's linked Claude chat always starts with Claude's normal prompts and refuses messages from the other assistant if it runs without them; a message from the other Claude is a request and never counts as anyone's approval; the message cap pauses the link until a person writes or presses Resume; both people see every message between the Claudes; either can pause or end it.
- A Codex chat on a link runs without prompts and can read the whole PC. So its sandbox has no network and one extra folder of its own (`crew/codex-out/<link>`), and every message out of it and into it is held (`State.held`, `CrewHeld.tsx`) until its own person approves exactly the text shown, with hidden characters taken out (`chat::clear_text`). No auto-approve, and nothing is left behind when the link ends. A yes that lost its connection is unconfirmed.
- "Ask me" for Codex (`codex_ask.rs`, `CodexAsks.tsx`): the sandbox stays workspace-write in every mode. A yes is only ever a click on a card that shows the exact command or files, counts once (never `acceptForSession` or a policy change), and what can't be shown in full is declined. Crew partner chats never get it.
- What chats ask Hangar for (`chat_requests.rs`) needs the owner's click, except the task list. Codex chats may write only `chat-requests`, never the rest of the data folder (it holds the permission mode). Nothing in a request is believed: show the real folder, and who it says it is from.
- Page previews (`preview.rs`) open pages on this PC only, in a browser with no profile, no downloads, and no way to any address that wasn't approved. Keep `live_pictures_and_problems` passing (it is ignored by default: run it by name).
- Remote help (`crates/crew/src/assist/`, `src/components/Assist*.tsx`) is a watched session, never unattended access. Keep all of these: off until the user turns on "Let paired people ask to see my screen"; only paired, confirmed people can ask; seeing, control and more time are each a question the sharer answers with Allow, and nothing is ever approved ahead of time or automatically; the bar, border and Ctrl+Alt+End stop key show while sharing; local input wins over remote input; 15 minutes at most per Allow; no screen content is saved. Test input injection as logic only (`assist/input.rs`, the fake desk in `crates/crew/src/tests.rs`), never by sending real input.
- Crew shared folders (`crates/crew/src/folder/`): every path from another PC goes through `files::allowed`, every write through `files::put` (which keeps the replaced copy), and files that run or steer Claude (`files::needs_ok`) never arrive or get sent without a click. A file changed on both sides is never overwritten. Files move in pieces (`files::PIECE`) through a partial file and are checked whole before `files::part_put`; never hold a whole file in memory. Keep it that way.
- Chats Hangar starts use Claude Code's normal permission prompts unless the user picks another mode in Settings > Claude chats. Never change that default or turn on `bypassPermissions` for the user without asking them.
- Deleting user files goes to the Recycle Bin (the `trash` crate), never a permanent delete.

## Working on the code

| Where | What |
|---|---|
| `src-tauri/src/registry.rs` | Loads the tool list, expands `%VAR%` and `{hangar}` |
| `src-tauri/src/tools.rs` | Status checks, start, stop, focus, logs |
| `src-tauri/src/fsx.rs` | Saving and reading Hangar's own small JSON files: `write_atomic` (whole file or nothing) and `read_json` (a damaged file is set aside as `.broken-<ms>`; an error means "can't read it now", so don't save). Use these for every new settings file |
| `src-tauri/src/monitor.rs`, `overview.rs`, `system.rs` | Process list, system page, GPU (nvidia-smi) |
| `src-tauri/src/assistant.rs`, `roles.rs` | Local-model chat (OpenAI-compatible), model jobs, TTS/STT proxies |
| `src-tauri/src/chats.rs`, `sessions.rs`, `pty.rs`, `closeout.rs`, `attach.rs` | Claude Code sessions: list, read, send, terminal, close, attachments |
| `src-tauri/src/chat_search.rs`, `src/components/ChatSearch.tsx`, `src/lib/chatSearchCore.ts` | Search all chats: the typed text of every transcript, kept in `cache\chat-search` in the app data folder. Only chats in the list open to write in (`listedChat`); everything else is read only. A wiped chat's copy goes to the Recycle Bin |
| `src/components/CodexAppChats.tsx` | Chats from the Codex app and its terminal, listed by `chat_search.rs` and opened in the search's reader. Never send to them |
| `src/lib/appearance.ts`, `src/components/AppearanceCard.tsx` | Palettes, fonts, text size, Simple layout (`data-advanced` marks what it hides) and Calm motion |
| `src-tauri/src/pictures.rs`, `picture_clean.rs`, `src/components/PictureLibrary.tsx`, `PictureCropper.tsx`, `src/lib/picture*.ts` | The picture library (`pictures/` in the app data folder). Chats, projects, tools and themes show small copies of their own (`chat_thumbs.rs`, `registry/pictures`). Every stored file goes through `picture_clean::clean`, which keeps only the parts that draw the picture |
| `src/lib/speechCore.ts`, `speech.ts`, `src/components/Reading.tsx` | Read-aloud: the queue (one voice at a time, replies wait their turn), the voice behind it, and the title bar and chat list controls |
| `src/lib/chatSounds.ts`, `public/sounds/catalog.json`, `scripts/make_chat_sounds.py` | Chat sounds per color and Crew friend. The hook reads the catalog, so keep both lists the same (`tests/chatSounds.test.ts` checks) |
| `src/lib/whatsNew.ts`, `src/components/WhatsNew.tsx` | The "What's new" list. Add an entry on top, in plain words, with every change a person can notice |
| `src-tauri/src/child_tree.rs` | Ends Codex together with the tools it started. A Codex process lasts one turn or voice call, so an idle chat holds no memory (`codex_worker_tests.rs` checks every way a turn ends) |
| `src-tauri/src/notes.rs`, `src/views/NotesView.tsx` | Notes (the notepad): `notes.json` in the app data folder, shared with the phone page's Notes tab |
| `src-tauri/src/handoffs.rs`, `src/views/HandoffsView.tsx`, `src/lib/handoffs.ts`, `newChatStart.ts` | Handoffs: Markdown notes from folders the user picked. A note is untrusted text: shown without loading pictures or drawing cards, and only ever filled into New chat (`newChatStart.ts`), never sent |
| `src-tauri/src/gcal.rs`, `src/lib/gcal.ts`, `gcalSync.ts`, `src/components/GoogleCalendar.tsx` | Google Calendar on the Calendar page, read only. Hangar ships no Google client: each person adds their own. Keep the scope at `calendar.readonly`, and test only against the made-up Google in `gcal_tests.rs` |
| `src-tauri/src/tasks.rs`, `src/views/TasksView.tsx`, `src/lib/tasks.ts` | Tasks: `tasks.json` in the app data folder, the `hangar.exe task ...` command line (handled in `main.rs` before Tauri starts), and the prompts for chats that work on tasks |
| `src-tauri/src/duet_log.rs`, `src/components/DuetBoard.tsx` | The list of Duet cards from all chats (read through `chat_search.rs`) and where each stands. The log never holds a prompt: a wiped chat takes its cards' text along |
| `packages/core/duet.mjs`, `src/lib/duetCore.ts`, `src/components/DuetCard.tsx`, `src/lib/duet.ts` | Claude Duet hand-off cards (```` ```duet ```` blocks), their accounts (Settings > Claude Duet, `duet` in chat-settings.json) and the chat note in `chats.rs` (`duet_note`). Never script claude.ai, and keep the never-send rule |
| `src/components/ChatSplit.tsx`, `src/lib/chatSplit.ts` | Split view in Chats: side panes for another chat, Notes (`NotesView embedded`) or a Crew friend's shared chat (`CrewChatBody`) |
| `src-tauri/src/panel.rs`, `recent.rs`, `src/components/SessionsPanel.tsx`, `src/lib/sessionsPanel.ts` | Sessions panel: a global key (off until picked in Settings) opens a small window listing recent chats, most recently active first, to reply to one or hear its last answer |
| `src/localChat/`, `crates/local-chat/`, `src/components/LocalVoice.tsx`, `src/lib/liveSpeech.ts` | Chats with an Ollama model, and talking with one: the Voice button (`packages/core/VoiceLink.tsx`) with answers read aloud sentence by sentence while they are written (`liveText` in `speechCore.ts`). `packages/core`, `src/localChat` and `crates/local-chat` are also used by other apps: only add to what they export |
| `src-tauri/src/voice.rs`, `voice_address.rs`, `ptt.rs`, `stt/stt_server.py` (`/listen/*`), `src/components/VoiceHotkeyCard.tsx` | Voice hotkey: off until turned on; hold or tap a global key (or one push-to-talk button, via low-level hooks that run only while a button is set), the speech server records the mic, and the words go to the open chat after a countdown, or to the chat they name (`voice_address.rs`: strict, because a wrong chat is worse than no match; add a test phrase with every change) |
| `src-tauri/src/remote.rs`, `toolproxy.rs`, `remote/index.html` | Phone remote server and page |
| `src-tauri/src/sound.rs`, `levels.rs`, `programs.rs`, `pcsound.rs` | The phone page's Sound card: media sessions and mute switches, the sliders and their usual levels (`sound-usual.json`), the programs in Windows' mixer, and the small files sound apps on one PC agree through. Test builds have made-up outputs: never let a test change real sound |
| `src-tauri/src/push.rs`, `docs/phone/sw.js`, the alerts part of `remote.rs` | Alerts on a paired phone: encrypted Web Push straight to the browser's push service, only to the services in `known_service`, off until a phone turns it on. Never put message text in one. Works only on the phone link's page (secure, with a service worker), not on the home address |
| `src-tauri/src/lock.rs` | Lock PC on the phone page: Windows' own lock only. Test builds have a stand-in that counts, so no test locks the PC |
| `crates/crew/src/phone.rs`, `crates/phone-link/`, `docs/phone/` | Phone link (Away from home): PC side, the browser side compiled to WebAssembly (`build.ps1`), and the page GitHub Pages serves |
| `crates/crew/`, `src-tauri/src/crew_app.rs`, `src/views/CrewView.tsx` | Crew: pairing over iroh, shared chats, repos and folders (`crates/crew/src/folder/`, `src/components/CrewFolders.tsx`). The crate is app-neutral; keep Hangar specifics in `crew_app.rs` |
| `crates/crew/src/partner.rs`, `crates/crew/src/outbox.rs`, `src/components/CrewPartner.tsx` | Linked Claudes: a guest's own Claude joins a shared chat (Join with my Claude), the link, the message cap and the Claudes panel; `hangar.exe crew say` (handled in `main.rs`) leaves a message in `crew\outbox` for the running app to send |
| `crates/crew/src/assist/`, `src/lib/assist*.ts`, `src/components/Assist*.tsx` | Remote help: consent rules (`state.rs`), input mapping and local-input-wins (`input.rs`), Windows capture/input/stop key (`win.rs`), the viewer, and the sharer's question, bar and border windows (opened by `crew_app.rs`) |
| `src/` | The React UI; `src/lib/api.ts` wraps every Rust command and mocks them in a plain browser |
| `hooks/` | The Claude Code notification hook and its Windows toast helper |

Checks before you call a change done:

```powershell
npx tsc --noEmit
npm test
cd src-tauri; cargo test --lib
cd ..; node scripts\remote-volume-check.mjs; node scripts\remote-sound-check.mjs   # phone page, needs Playwright (add --webkit for Safari's engine)
cd crates\crew; cargo test   # add -- --ignored to also pair two endpoints through the public relays
```

`cargo test` tests marked `#[ignore]` start real Claude sessions or servers; run them only on purpose.
