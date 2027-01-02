# Hangar

One front door for all the local tools on your Windows PC: AI servers, image and video apps, scripts, little web UIs. Hangar starts and stops them, shows which are running, opens their pages in tabs, and keeps an eye on your CPU, RAM and GPU. It also has a home for your Codex and Claude Code sessions, a local-model assistant, and a phone page you can use at home or, if you switch it on, from anywhere.

Hangar has no account and no server of its own. What leaves your PC is listed under [Privacy](#privacy).

## What's in it

- **Tool launcher.** Your tools grouped by theme, each with a live status light, Start, Stop, Open, its log and its folder. Web tools open inside Hangar as tabs.
- **Ctrl K search** across tools, projects and actions.
- **System page.** CPU per thread, RAM, drives and network, plus GPU load, VRAM, temperature and power on NVIDIA cards (it reads `nvidia-smi`; AMD and Intel GPUs show no GPU numbers).
- **Process panel.** Click a meter in the title bar to see what is using it, grouped by your tools instead of a wall of `python.exe`. Windows system processes can't be killed from it.
- **Assistant dock (Ctrl J).** Chat with local models through Ollama, LM Studio or koboldcpp. Model "jobs" (Quick, Writer, Coder, Deep think) pick the right installed model. It knows your tool list and can hand you a button to open one. It has a mic (local Whisper on the CPU) and read-aloud (Kokoro).
- **Chats panel.** Every Claude Code session on the PC, background jobs included. Read them as a conversation, reply, attach files, open a live terminal, or start a new one. **Split view** (the button next to the board icon) shows two, three (1 & 2 or 2 & 1) or four panes: each side pane holds another chat, your notes, or a chat a Crew friend shares with you. Chats friends share with you are also listed at the top of the panel under **Shared with you** (marked with a two-people icon) and open like your own.
- **Search all chats.** On the Chats page (or Ctrl Shift F there, or Ctrl K anywhere): type a word and get every Claude and Codex chat on this PC where it was said, finished ones too. A result opens the chat at that message. Codex chats that were not started in Hangar open to read only; *Codex app and terminal*, at the bottom of the chat list, lists them. What it keeps for searching stays in Hangar's app data folder. **Settings > Appearance** can also list your current chats in the side panel.
- **Bell and notifications.** A chime and a Windows notification when Claude finishes or needs you, with "Open conversation" and "Read aloud" buttons. **Notifications** in the side menu lists those together with Codex chats, calendar reminders, Crew, chat requests, tools that stopped and updates. There you pick a sound, volume, mute and Windows notification for each kind, set quiet hours, or go quiet for an hour. Every chat color and Crew friend can have its own sound (**Settings > Chat sounds**, 27 to pick from). Replies that are read aloud wait their turn, with pause, skip and stop in the title bar.
- **Appearance.** Settings > Appearance: six color palettes (including a light one and high contrast), five fonts, five text sizes, a Simple layout that hides the meters and extras, and Calm motion.
- **Calendar.** Add events and reminders in local time. Open an event to edit or remove it. Reminders appear inside Hangar and catch up the next time it opens. Calendar data stays in the desktop app's local storage. *Connect Google* shows your Google Calendar too, read only: the page walks you through making your own free Google client (Google's Personal mode, so the sign-in doesn't end after a week), you pick which calendars show, and Google's pop-up reminders can show in Hangar. Hangar asks Google only for `calendar.readonly`; the client, the sign-in and the copied events are encrypted for your Windows account, and *Disconnect* ends the access at Google and deletes the sign-in and the copies.
- **Continue a personal chat.** Choose Claude or either Codex slot at the top of the conversation, then send the next message. The new chat gets the saved conversation text, including earlier messages beyond the display limit. Tool steps stay out. The original chat remains available. The selected model's context limit still applies.
- **Effort.** Set effort when starting a chat or at the top of a conversation. Codex applies it to the next turn. Changing Claude effort opens a continuation when you next send, keeping the setting local to that session. Available levels depend on the model.
- **Ask a chat.** Pick another personal chat and send a question. Leave the reply option on to bring the answer back in a source card. Keep Hangar open for the return trip. If another message intervenes, open the other chat to read the answer there.
- **Usage.** Open Codex usage for account limits. Compare devices to see the combined recorded tokens over the last day and each reporting device's share.
- **Tasks.** What is left open after a piece of work, split into *Your turn* (waiting on you) and *Claude's queue* (a later session can do it). Claude chats that Hangar starts add tasks as they finish; *Work through tasks* hands Claude a whole list in one chat. See [Tasks](#tasks).
- **Claude Duet hand-offs.** If you use Claude Duet (Anthropic's cloud agent), chats can suggest web research, email drafting and similar cloud work as a card: *Send to Duet* copies the prompt and opens Duet for you to paste, *Pull result* brings the answer back into the chat. Off until you switch it on. See [Claude Duet hand-offs](#claude-duet-hand-offs).
- **Sessions panel.** Pick a key in **Settings > Sessions panel** and it works anywhere in Windows, even over a full-screen app: a small list of your recent Claude chats, the one you were last in first. Press 1-9 to pick one, type a reply and press Enter, press R to hear its last answer, Esc to go back to what you were doing. Off until you pick a key.
- **Talk with a local model.** A chat with an Ollama model has a *Voice* button above its message box. Press *Start talking*, speak, and pause: the answer is short and is read aloud while the model is still writing it. Talk over it to stop it. The panel shows which model answers and offers a smaller one when the chat has a big one. Needs Ollama, the speech-to-text server and a read-aloud voice (both below); it all runs on your PC.
- **Voice hotkey.** Turn it on in **Settings > Voice hotkey**. Hold the key (Ctrl+Alt+Space unless you pick another) anywhere in Windows and talk, let go to send; or tap it and it sends when you stop talking. The words go to the chat you have open (with *New chat* open, into its message box) after a short countdown (press the key again to cancel, or say "never mind"). To send to another running chat, start with its name: "tell garden planner to add a day" or "to garden planner: add a day" (after "the", also say "chat"). Hangar does this only when exactly one chat fits, and the pop-up names it before anything is sent; you can turn it off. You can also set one push-to-talk button, such as a mouse thumb button. The stop key (F9 unless you pick another) ends a recording or a voice call without sending. What you said is kept on your PC for 3 days (the sound of a message that was sent only for an hour), in a folder you can change, so a stopped or failed message can still be sent or deleted. Needs the speech-to-text server below plus `pip install numpy sounddevice`; speech stays on your PC.
- **Handoffs.** Notes that let a new chat go on with older work. Pick the folders that hold them (none until you do; the short notes *Done & wipe* writes can be listed too). Markdown notes show newest first: read one, pick a project folder, and *Start a new chat* opens New chat with the note filled in for you to check and send. *Mark done* moves a note to a `done` folder next to it, *Delete* asks and uses the Recycle Bin.
- **Notes** (a tab of *Tasks*; Settings > Appearance can give it a button of its own). A notepad of sticky notes for ideas that aren't worth a task: each saves itself as you type, with ten colors, a priority (high sorts first and gets a red edge), a card size (small, medium, large, or wide), pin, project tag, search, filters and *Make it a task*. Claude chats can jot one with `hangar.exe task jot`. Deleting only moves a note to *Deleted notes*, where it can be restored. The phone page has the same notes.
- **Phone remote.** A phone page for your chats, tools and meters, served by Hangar on your home Wi-Fi. With **Away from home** on, the same page works from anywhere, on Android or iPhone, with nothing to install: scan one QR code. Each phone pairs once. Off until you switch it on. Its PC tab also has the PC's [sound and Lock PC](#sound-and-lock-pc-on-the-phone): turn the PC down or lock it from another room.
- **Crew.** Work with friends who also run Hangar, anywhere: pair once with a security code you compare together, then share chosen Claude chats (they suggest messages, you approve them) git repos (they propose changes, they go in once approved) and folders (their copy can update by itself), or help each other with **remote help** (see their screen, and with a second Allow, use their mouse and keyboard). Off until you switch it on. See [Crew](#crew).
- **Desktop assistants.** Install either CLI or both. Open **Settings > Assistant accounts**, sign in through your browser, then choose a trusted folder under **Chat permissions and workspace**. In **Chats > New chat**, pick Claude or Codex and check the folder before sending. Hangar remembers the assistant after the first successful launch.
- **Gas saving.** A switch in New chat and the Claude usage panel for when your limits run low. New chats start on a smaller model with medium effort unless you pick one yourself. A long chat tells you how much it reads again with every message and offers to go on in a fresh one: it writes a short note, and New chat opens with it for you to check.
- **Tokens.** See which projects and chats used the most tokens over the last day, week or month, Claude and Codex together. Open it from the Claude meter (*By project and chat*) or with Ctrl K. It counts the logs Claude Code and Codex keep on your PC; nothing is sent anywhere. The first count can take a few minutes.
- **Usage meters.** The title bar shows Claude and Codex limits from local readings. A dash means there is no current reading. Click a meter for details. Open System to see which programs and projects used the CPU and GPU while the page was open.

## Start a Codex chat on another Windows PC

1. Install Codex CLI on the new computer. Check that `codex --version` works in a new terminal, then restart Hangar.
2. In **Settings > Assistant accounts**, select **Codex 1** and click **Sign in to Codex**. Finish the browser sign-in with your own account. Wait for **Connected**.
3. In **Chat permissions and workspace**, select your own project folder. In **Chats > New chat**, select Codex, confirm your account and folder and send a short message.
4. To add a second login, select **Codex 2** in Settings and repeat sign-in. Check which account is in the browser before confirming. Switch the account for new work in Settings or New chat. The title bar follows that selection. Replies in an existing chat always use that chat's original slot.

Each Windows user gets separate local app data. Hangar gives each Codex slot its own `CODEX_HOME` under local app data. Sign in again on each PC. Chat history, credentials, local CLI configuration and project files do not follow you to a new computer. Anyone using the same Windows login can see both sets of chats and use both accounts. Use separate Windows logins for separate people. To use Claude, install native Claude Code and click **Sign in to Claude**.

## Requirements

- Windows 10 or 11 (Hangar uses Windows APIs throughout).
- [Node.js](https://nodejs.org) **22.18 or newer** (`npm test` runs the TypeScript tests directly).
- [Rust](https://rustup.rs) stable with the MSVC toolchain, plus the "Desktop development with C++" workload from the Visual Studio Build Tools.
- WebView2 (already installed on Windows 11).
- Optional:
  - Codex CLI on PATH for desktop Codex chats. Keep Hangar open during a turn.
  - [Claude Code](https://claude.com/claude-code), **installed with its native installer** so `claude.exe` is on PATH (an npm install's `claude.cmd` can't be started by Hangar). The Chats panel needs a version with background sessions: check that `claude agents --help` works.
  - Python 3.10+ for the speech-to-text server and the notification hook.
  - [Ollama](https://ollama.com), LM Studio or koboldcpp for the assistant.
  - Windows Terminal (for "open in terminal") and VS Code (for "Show in VS Code").

## Quick start

```powershell
git clone https://github.com/SSCanine/hangar.git
cd hangar
npm install
npm run tauri build -- --no-bundle
.\src-tauri\target\release\hangar.exe
```

On first run Hangar copies `registry/tools.example.json` to `registry/tools.json` (and `model-roles.example.json` to `model-roles.json`). Edit `tools.json`, or use **Add a tool** in the app, to list your own tools. Updates never overwrite these files: when an update brings new built-in themes, tools or model jobs, Hangar adds just those to the end of your lists, once. Anything you changed stays as you left it, and anything you removed is not put back (`registry/defaults-seen.json` remembers what was offered).

Run the exe where it was built. Hangar finds its folder by walking up from the exe, so moving or renaming the whole clone is fine. An exe copied somewhere else on its own keeps its lists in `%APPDATA%\app.hangar.desktop\registry` instead.

For development, `npm run tauri dev` runs it with hot reload (the UI dev server uses port 3620).

**Using Claude Code?** Open this folder in Claude Code and say "set up Hangar for me". [CLAUDE.md](CLAUDE.md) walks it through the whole setup, including finding your tools.

## Your tool list

`registry/tools.json` is yours and is never committed. Each tool looks like this:

```json
{
  "id": "comfyui",
  "name": "ComfyUI",
  "theme": "image",
  "description": "Node-based image generation.",
  "kind": "web",
  "url": "http://127.0.0.1:8188/",
  "port": 8188,
  "embed": true,
  "gpu": true,
  "start": { "cmd": ["python", "main.py"], "cwd": "%USERPROFILE%\\ComfyUI", "window": "hidden" },
  "stoppable": true,
  "folder": "%USERPROFILE%\\ComfyUI"
}
```

| Field | Meaning |
|---|---|
| `kind` | `web` (has a page), `app` (a desktop program), or `service` (a background server) |
| `url`, `port`, `health` | Where it answers. Status uses `url` + `health` when given, else a TCP check on `port` |
| `embed` | Open the page inside Hangar instead of the browser |
| `start.cmd` | Program and arguments, one per item. `start.window` is `hidden` (output goes to the tool's log), `minimized` or `console` |
| `start.env` | Extra environment variables. `PATH_PREPEND` is put in front of `PATH` |
| `exe` | For desktop apps: the program to start, and how Hangar finds its window |
| `folder` | The tool's folder, for "Open folder" and for grouping its processes |
| `stoppable` | Show Stop. Stop ends whatever listens on the tool's port |
| `gpu` | A GPU tool. Hangar asks before starting it, and can free Ollama's VRAM first (`unload_on_gpu_start` in the model jobs file) |
| `autostart` | Start with Hangar (the switch in the tool editor). Off by default. Tools start one after another and one that runs already is left alone, so it needs a `port` or an `exe` to look for. GPU tools start without asking |
| `restart_stuck` | Turn on restarts the app when its program runs but its port stays dead |
| `phone_open` | The phone remote may open this tool's page: it gets a tile on the phone's Apps tab. `"phone": false` hides a tool from the phone entirely |
| `phone_icon`, `phone_color` | The tile's picture (`home`, `music`, `list`, `book`, `game`, `camera`, `light`, `money`, `receipt`, `heart`, `dog`, `paw`, `bone`) and its color (`#rrggbb`). Without them the tile shows the tool's first letter |
| `also_themes` | Extra themes the tool also shows up in |
| `part_of` | Merge a helper into another tool's row (a tool id) |
| `hosted_in` | `{ "tool": "<id>", "tab": "<name>" }` when the tool is a tab inside another app |
| `parts` | Helper tool ids shown nested inside this one |
| `token_file` | A JSON file whose `token` value is added to the page address as `?k=TOKEN` |
| `env_strip_claude` | Start the tool without Claude Code's environment variables |
| `notes` | Shown on the tool's row |

**Your own pictures.** Right-click a chat, tool or theme and choose **Picture** to pick one from the picture library, or open the library itself from Settings or with Ctrl K. Add JPEG, PNG, WebP, GIF or BMP pictures (up to 64 MB) by choosing, dropping or pasting them, and crop them to a square. You can rename a picture, crop it again, use it in several places, and remove it: Hangar says where it is still used, and it goes to the Recycle Bin. Animated GIF and WebP files up to 10 MB and 2048 pixels keep moving (not on the phone page, and not with Calm motion on). Stored copies hold no camera data or location. The library is the `pictures` folder in Hangar's app data.

You can also add pictures for tools and themes by hand. Put small PNG files (up to 128 KB, 48 x 48 or larger looks best) in `registry/pictures/tools/` and `registry/pictures/themes/`, named after the tool's or theme's `id`: `comfyui.png` shows beside ComfyUI. Then press Ctrl K and choose **Reload the tool list**. They stay on your PC and are never committed.

Paths can use `%VARIABLE%` (for example `%USERPROFILE%`, `%LOCALAPPDATA%`) and `{hangar}` for the Hangar folder, so a list can be shared without anyone's user name in it. Saving a tool from the app writes the resolved paths back to your own file.

**Tool ids Hangar knows about:** `ollama`, `lmstudio` and `koboldcpp` are where the assistant dock talks to (it uses the tool's `url` plus `/v1`, or the default port when the tool isn't listed); `kokoro` is the read-aloud voice; `hangar-stt` is the mic's speech-to-text. Keep those ids if you want those features to start the tools for you.

The Projects page reads the optional `registry/projects.json` (see `projects.example.json`).

## Model jobs

`registry/model-roles.json` maps jobs (Quick, Writer, Coder, Deep think) to Ollama models, best first; the first one you have installed is used. The defaults suit a GPU with about 24 GB of VRAM. On a smaller card, put smaller models first (for example `qwen3:8b` and `qwen2.5-coder:7b`), or pick a model per job in the dock (gear icon).

## Updates

**Settings > Updates > Check for updates** looks for new changes on GitHub and lists them. **Install update** brings them into your Hangar folder (`git pull`, only a fast-forward of `main`), runs `npm install` when the packages changed, and builds a new hangar.exe in the background while you keep working. **Restart Hangar** then switches to it.

**What's new** (beside it, or Ctrl K) lists the latest changes in plain words. A small dot on Settings shows after an update until you have looked.

You can also ask in a chat: "update Hangar and restart it". The chat runs `hangar.exe update`, Hangar shows you what is new, and **Update and restart** does the rest. The restart waits until no Codex chat is working and nothing is left to send, counts down 10 seconds (**Not now** stops it), and opens the same chat again.

It needs a git clone of Hangar plus the build tools from setup (Git, Node, Rust). It never throws away local work: uncommitted edits stop the update, other branches are kept, and a `main` with its own commits isn't overwritten. During the build the running hangar.exe is renamed to hangar.prev.exe; if the build fails it is put back.

## Claude chats and permissions

Chats that Hangar starts (from the Chats page or the phone) use Claude Code's normal permission prompts by default; answer them in the chat's Terminal tab. **Settings > Claude chats** can switch new chats to "Allow edits" or "Never ask" (`bypassPermissions`). "Never ask" lets Claude change files and run commands without asking, and anyone with a paired phone can start such a chat, so only use it if you understand that.

**Settings > Claude chats > Start new chats in** picks the folder new chats start in (New chat, Phone access and the phone page), for example your projects folder. Empty means your home folder. You can still pick another folder for one chat.

"Done" on a chat stops it and moves its transcript to `%USERPROFILE%\.claude\chat-archive` (nothing is deleted). Claude Code's own `--resume` list no longer shows archived chats.

## Tasks

The **Tasks** page keeps what is left open after a piece of work. Each task has a title, an optional project (a folder or a name), who it waits on (*me*: an approval, a test or a decision; *claude*: a follow-up a later session can do), a priority, one concrete next step, notes and a log. The tabs are *Your turn*, *Claude's queue*, *All open*, *Done* and *Notes*; the rail badge counts what is waiting on you. On a card, *Done* asks what was done, *Hand to Claude* flips who it waits on, and *Start a chat on this* opens a new chat about it (in the task's folder when that exists).

**Work through tasks** (on *Claude's queue* and in the page header) starts one new chat that works through the tasks you tick, marks each one done, and hands anything that needs you back as your task. With *Use agents in parallel* on, Claude runs tasks that don't depend on each other in subagents, which is faster and uses more of your usage. The chat uses the permission mode from Settings > Claude chats, so an unattended run may stop and wait for an answer.

With **Settings > Claude chats > Keep a task list** on (the default), chats Hangar starts get a short added instruction (`--append-system-prompt`) to check the open tasks for their folder at the start and to log what they leave open when they finish. Your own `CLAUDE.md` and Claude Code settings are not touched. Tasks are kept in `%APPDATA%\app.hangar.desktop\tasks.json` (with a `.bak` copy), and the command line works whether or not Hangar is running:

```
hangar.exe task add "<title>" [-p project] [-w me|claude] [-n "<next step>"] [-d "<notes>"] [-P high|normal|low]
hangar.exe task done <id> -m "<what was done>"
hangar.exe task note <id> "<text>"
hangar.exe task update <id> [-t title] [-p project] [-w me|claude] [-n next] [-d notes] [-P priority] [--reopen]
hangar.exe task drop <id> [-m "<why>"]
hangar.exe task list [-p project] [-w me|claude] [--all] [--json]
hangar.exe task jot "<idea>" [-p project] [-c color] [-P high|normal|low]   (a note, not a task)
hangar.exe task notes [-p project] [-q words] [--deleted] [--json]
```

Adding an open task with the same title and project as one already on the list adds a note to that task instead of a copy. `list -p <folder>` also shows tasks of a folder above it. In Command Prompt or PowerShell the output of the release build can show up after the next prompt; piping it (`hangar.exe task list | more`) waits for it.

## Claude Duet hand-offs

[Claude Duet](https://claude.ai/duet) is Anthropic's cloud agent on paid Claude plans. It has its own browser and works through the connectors on your Claude account (Gmail, Google Calendar, Google Drive and more), so it suits work that needs nothing on your PC: web research, comparing options, reading public documents, drafting emails, calendar and Drive work, and waiting on replies.

Turn it on in **Settings > Claude Duet > Offer Duet hand-offs in chats**. Chats Hangar starts after that get a short added instruction: when a task suits Duet, Claude writes it as a ```` ```duet ```` block, which Hangar shows as a card.

- **Send to Duet** copies the prompt and opens claude.ai/duet; paste it there (Ctrl+V, Enter). Duet has no API and claude.ai must not be scripted, so this one paste is yours. Every card adds a standing rule: Duet never sends email or messages for you, it writes them out for you to send. It also tells Duet to save the result as a Google Doc titled `[Duet <id>] <title>` in a Drive folder called *Duet Inbox* (or as an unsent Gmail draft).
- **Pull result** types a message into the same chat asking Claude to fetch that doc through your Google Drive (or Gmail) connector and carry on.
- **Duet cards** (the button in Chats, there while Duet is on) lists the cards from every chat: ready to send, with Duet, result pulled, done. Search them, open the chat a card is from, mark one done or hide it. Hangar keeps where each card stands, with its title and chat, in `duet-log.json` in its data folder; the prompts stay in the chats. On the phone page a card can be read, and *Copy prompt* copies the same text as on the PC.

**More than one Google account?** Add each account connected to Claude under *Google accounts connected to Claude*. With two or more, Hangar asks which one Duet should use by default, and every card shows the account it goes to, with a menu to switch before you send. Claude may also name an account on a card when a task clearly belongs to one. The card tells Duet to read, draft and save only in that account. Pull result reads the result through your chats' own Google connectors: if those are signed in to a different account than Duet saved to, share that account's *Duet Inbox* folder with them, or paste Duet's reply into the chat. Your accounts are kept in `%APPDATA%\app.hangar.desktop\chat-settings.json` and never leave your PC except in the prompts you paste into Duet.

## Optional setup

**Chimes, notifications and the bell.** Add Hangar's hook to `%USERPROFILE%\.claude\settings.json` for the `Stop` and `Notification` events:

```json
{
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "pythonw.exe", "args": ["C:\\path\\to\\hangar\\hooks\\hangar_notify.py"], "timeout": 15, "async": true }] }],
    "Notification": [{ "hooks": [{ "type": "command", "command": "pythonw.exe", "args": ["C:\\path\\to\\hangar\\hooks\\hangar_notify.py"], "timeout": 15, "async": true }] }]
  }
}
```

Use the full path of `pythonw.exe` if it isn't on PATH. Then run `powershell -ExecutionPolicy Bypass -File hooks\register.ps1` once, so Windows notifications show as "Hangar" and their buttons open it.

**Speech-to-text for the mic.** `pip install faster-whisper fastapi uvicorn python-multipart`. The `hangar-stt` tool starts `stt/stt_server.py` on first mic use; if `python` on your PATH is the Microsoft Store stub, put your real `python.exe` path in its `start.cmd`. `HANGAR_STT_MODEL` picks the Whisper model (default `small`), which is downloaded from Hugging Face the first time. The voice hotkey also needs `pip install numpy sounddevice` and uses two more models, `HANGAR_STT_LIVE_MODEL` (default `base.en`, the live text) and `HANGAR_STT_FINAL_MODEL` (default `small.en`, the final pass), loaded only once the hotkey is on.

**Read-aloud voices.** Run [Kokoro-FastAPI](https://github.com/remsky/Kokoro-FastAPI) on port 8880, for example `docker run -p 8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest`, or set `HANGAR_TTS_URL` to another Kokoro-compatible server.

**Claude usage meter.** Set Claude Code's status line to `node C:\path\to\hangar\tools\claude-usage-statusline.mjs` (with `"refreshInterval": 60`). It only reads the usage numbers Claude Code passes to every status line and never touches your credentials. Usage numbers appear on Pro and Max plans.

**Phone remote (home Wi-Fi).** Settings > Phone remote > switch it on, then Pair a phone. If your network is set to Public, run `scripts\allow-remote-firewall.ps1` as administrator once (it opens port 3622 to your local network only).

**View only.** Each paired phone has a *View only* switch in the same card. Such a phone reads chats, notes, tools, sound and meters, and Hangar refuses everything else it asks for: sending, starting, stopping, closing, the Terminal, tool pages, sound changes and Lock PC. It counts at once, at home and away.

**Away from home.** In the same card, switch on *Away from home*, then press *Pair a phone* and scan the QR code with the phone's camera. The phone opens Hangar's phone link page (a static page in this repo's `docs/phone`, served by GitHub Pages), which connects to your PC over an encrypted [iroh](https://iroh.computer) link and pairs in one go. Add it to the Home Screen to keep it. Nothing opens on your router, and there is no account to set up.
- The QR code carries your PC's key and a link secret. They stay on the phone; the website never sees them (they're after the `#` in the address). The phone still needs its own pairing token for every request, exactly as at home.
- Traffic goes directly between phone and PC when the networks allow it, otherwise through a public relay that only passes encrypted data along. Pages load more slowly than at home on the first visit; after that they're cached on the phone.
- *Reset the away link* cuts off every phone using it away from home until it scans a new code, and stops alerts on every phone. Unpairing a phone works as usual.
- **Alerts on the phone.** With Away from home on, the phone page's PC tab has *Alerts on this phone*: an alert when a Claude or Codex chat finishes or needs you. It is off until you turn it on, per phone. An alert says only that, or also the chat's name if you ask for it, never what was said. Notifications > Sounds and quiet hours has a *Phone* switch for each kind, and quiet hours count. Hangar has to be running on the PC.
  - Your PC sends the alert straight to the notification service of the phone's browser (Apple, Google, Mozilla or Microsoft), encrypted so that only your phone can read it. That service sees your PC's internet address, which phone it is for, and when. Unpairing a phone ends its alerts.
  - On iPhone and iPad (iOS 16.4 or later) alerts only work in the Home Screen app, which doesn't share Safari's storage. In Safari, tap *Copy the link* on that card, add the page to the Home Screen, open the icon, paste the link, and pair it with a new code.
- Web tools' own pages (the Open button) only open on the home Wi-Fi. Starting and stopping them works anywhere.
- The page's code is built from `crates/phone-link` with `crates/phone-link/build.ps1`. A fork can serve its own copy and point `HANGAR_PHONE_PAGE` at it.

### Sound and Lock PC on the phone

The phone page's **PC** tab works with whatever sound hardware Windows knows: speakers, a headset, Bluetooth, a screen, a mixer.

- **What is playing.** Pause, play and skip for the apps and browser tabs Windows lists.
- **Outputs.** Each one has a mute switch and its level. Tap its line for a slider, and drag the handle; tapping or scrolling over it changes nothing. It goes down at once and up in small steps. The level an output had before Hangar's first change is kept, and *Back to usual* returns to it exactly. *Make this the usual level* sets a new one.
- **Mute everything** and **Bring sound back.** Bring sound back switches on only what was on before, and never touches a level.
- **Programs.** Each program's own volume, as in Windows' volume mixer, so you can turn down the browser and leave the rest. A browser has one level for all its tabs.
- **Lock PC** (under *Power*). Locks Windows, nothing else: no sleep, no shutdown, and unlocking happens at the PC. Sound, chats and downloads go on. While a streaming, recording or DJ program is open it asks first, because a locked PC can't show its screen.

Every paired phone can use all of this, as it can the chats and the terminal, so pair only phones you trust. Nobody else can: each request needs a paired phone's token.

**Claude phone app access (through Anthropic).** Separately, the Chats page has a "Phone access" switch that runs Claude Code's own `claude remote-control` in a folder you pick, so the Claude phone app and claude.ai/code can start and drive sessions on this PC. That connection goes through Anthropic and your Claude account, not your home network. It is off until you switch it on, and it stops when Hangar closes.

**Embedded tools talking to Hangar.** A tool page embedded in Hangar can ask it to open a Claude chat with `window.parent.postMessage({ type: "hangar:open-chat", id, session_id, name, cwd }, "*")`, or to show the close dialog with `type: "hangar:close-chat"`. Hangar only listens to pages served from a registered embedded tool's address.

## Settings by environment variable

| Variable | What it does | Default |
|---|---|---|
| `HANGAR_HOME` | The Hangar folder (holds `registry\`) | found from the exe's location |
| `HANGAR_REGISTRY` | Path to a different `tools.json` (the other lists stay in the Hangar folder) | `registry/tools.json` |
| `HANGAR_ROLES` | Path to a different model jobs file | `registry/model-roles.json` |
| `HANGAR_TTS_URL` | Kokoro-compatible speech server | `http://127.0.0.1:8880` |
| `HANGAR_STT_MODEL` | Whisper model for the mic | `small` |
| `HANGAR_HIDE_CWD` | Hide Claude sessions whose folder contains this text (helper processes) | not set |

## Crew

Crew pairs your Hangar with someone else's, at home or across the internet, and lets you share chosen things with them. Nothing else on your PC is visible to them: no other chats, files or history. Turn it on in the **Crew** page.

1. **Pair.** Press *Invite someone* and send the invite text privately. It works once, for 30 minutes. When they paste it into their own Crew page, both screens show a 16-digit security code. Compare the two by voice, video or in person, then press *The codes match*. A side that hasn't confirmed answers nothing.
2. **Share a chat.** Right-click any chat in Chats and pick *Share with Crew…* (or use the Crew page). Pick a chat and the people who may see it, and whether they see the earlier messages. They read it live and suggest messages. Each suggestion waits in *Waiting for you* until you send it (as is, or edited) or drop it. You can set a person to *auto-accept* in one chat; that only works while the chat asks before edits and commands, so a chat running in "Allow edits" or "Never ask" mode holds every guest message for you.
   - **Room.** Every shared chat has a room beside it (the **Room** button in the chat's header): messages and pictures between the people in it. Claude never reads the room and it costs no tokens. To hand a room message to Claude, hover it and press *Give to Claude*: it goes into the chat's message box, where you can still edit it. The owner's app keeps the room (`%APPDATA%\app.hangar.desktop\crew\talk`), the last 1000 messages; pictures are PNG, JPEG, GIF or WebP up to 10 MB. A new room message from someone else pops up as a notice at the top right for 5 seconds (hover to keep it), then waits as a badge in the title bar; click either to answer in a window over whatever you're doing, split view included. Rooms you have on screen don't notify.
3. **Share a repo.** Pick a git repo folder, the people, and the rule: *everyone approves* or *any one approves*. They get their own copy (*Get a copy*), work on branches with their own Claude, and *Propose* a branch. You propose your own branches the same way. A proposal merges into your folder's shared branch once the rule is met; when that branch is checked out with uncommitted changes, it waits until you press *Merge now*. *Get latest* brings everyone's copy up to date. *Branch off* keeps your copy as your own and stops following.
4. **Share a folder.** Swap files without git, like a small shared drive between your PCs. Press *Share a folder*, name a new one or pick one you have, and pick the people. They press *Get a copy* and choose where it goes, for example a game's addon folder.
   - **Updates.** With *Update automatically* on, your changes reach their copy within about 15 seconds while both apps are open. With it off, they press *Get updates* when they want them. Only changed files are sent.
   - **Both ways.** Each person can only read until you switch on *can change files* for them. Then they can send their changes back with *Send changes*, or by themselves once they turn on *Send mine too*.
   - **Nothing is lost.** A file you both changed is never overwritten: the copy shows it and asks which version to use. Anything replaced or deleted is kept under *Old copies* (up to 20 GB a folder; older ones go to the Recycle Bin). If most of a folder vanishes at once, automatic updates stop and ask.
   - **What waits for a click.** Programs, scripts (`.exe`, `.dll`, `.bat`, `.ps1` and the like) and files Claude, git or an editor obeys (`CLAUDE.md`, `.claude`, `.mcp.json`, `.vscode`, a file named `config`) never arrive by themselves, and a friend can't send them into your folder.
   - **What's left out.** `.git`, `.env` files, SSH keys, `node_modules`, links to other folders, and files over your *Largest file* setting (10 GB unless you lower it; your friend's setting counts too). A folder holds at most 10,000 files and 100 GB.
   - **Big files** travel in pieces. A lost connection or *Pause* costs nothing: the next update goes on where it stopped. Small files go first, and nothing starts that would fill the drive. Files over 256 MB need this version on both PCs.
5. **Compare usage.** Each friend has a *Share usage* switch, off until you turn it on. A friend you share with sees your Claude numbers in their usage panel (click the % in the title bar), under *You and your friends*: your weekly % of your own plan, the 5-hour %, and the tokens this PC used this week by model. Never chat text, file names or folders; the receiving side keeps only those numbers.
6. **Remote help.** See a paired person's screen to help them with something, like signing in, the way Quick Assist works. It's a short session they watch, never unattended access.
   - **Turning it on.** *Let paired people ask to see my screen* (in the Crew page) is off until you switch it on. While it's off nobody can even ask. You don't need it on to help someone else.
   - **Asking.** Press *Ask to see screen* next to a person (or the screen button in a room's header) and add a short reason if you like. They get a prompt on top of everything: "[you] wants to see your screen", with *Allow* and *No*. It never takes their focus, Allow works only after a moment, and a prompt left alone closes after 60 seconds as a no. Nothing can be approved ahead of time. Requests from anyone who isn't paired and confirmed are ignored.
   - **Seeing and controlling.** Their screen opens in a window here (about 8 pictures a second, sent only when something changed, at most 1600 pixels wide). *Ask for control* is a second question they must allow. With control, your mouse and keys over their screen go to their PC. Their own mouse and keyboard always win: when they use them, your input pauses for a second.
   - **On the shared screen** a colored border (gold for viewing, red for control) and a bar stay on top: "[name] is viewing your screen", time left, *View only* and *Stop*. **Ctrl+Alt+End** stops it too. A session ends by itself after 15 minutes; the helper can ask for more time, which needs another Allow. Stop on either side ends it on both at once.
   - **Limits.** Windows security prompts ("Do you want to allow this app to make changes?") and Ctrl+Alt+Del run on a secure screen that can't be seen or clicked remotely: the person sharing clicks those. Apps running as administrator can't be controlled either. Sharing your screen works on Windows only.
   - **Nothing is recorded.** Pictures live in memory only. Each side keeps a short log (who, when, how long, view or control) in `%APPDATA%\app.hangar.desktop\crew\assist-log.json`, shown under *Recent sessions*.

How it connects: each Hangar has its own key (in `%APPDATA%\app.hangar.desktop\crew`). Connections use [iroh](https://iroh.computer): encrypted end to end, direct between the two PCs when the network allows it, otherwise through a public relay that only passes encrypted data along. Repos travel as git bundles over the same connection, so no one needs a GitHub account. The code is in `crates/crew`, so other apps can use the same protocol and pair with Hangar.

## Ports

| Port | What |
|---|---|
| 3620 | UI dev server (`npm run tauri dev` only) |
| 3621 | Speech-to-text server (`stt/stt_server.py`) |
| 3622 | Phone remote (off until switched on) |

## Privacy

**Desktop assistants.** Signing in starts the selected provider CLI. Its own login flow manages credentials. Sending a chat can send your prompt, relevant files and tool results to that provider under its own settings. Only select workspaces you trust. Codex runs in workspace-write mode and keeps its own local sessions. Hangar also keeps chat text, folder, thread ID and short tool labels under its local app data folder. Archiving hides a chat and keeps its history. The Codex meter reads numeric limits from recent local session logs. Switching slots resets the meter until the selected profile has a reading. The Claude terminal and phone controls remain Claude-specific.

**Continuations and messages.** Switching assistants sends conversation text to the chosen assistant. A chat can request a message with `hangar chats ask "<name>" "<question>"` or use `chats send` for one-way delivery. Check the claimed source, choose the destination and review the text before approving. Messages include the source chat name, ID and folder. Returning an answer can start another turn. Shared chats and Crew partners are excluded. Hangar waits up to ten minutes for a confirmed reply.

**Chats that start chats.** Ask a Claude or Codex chat to open another one ("start a Codex chat for the tests"). It runs `hangar.exe chats new`, and Hangar shows you a card with the assistant, the folder, what the new chat may do without asking and its first message. Nothing starts until you click **Start chat**. The card says who the request claims to come from, because any program on your PC can write one. Codex chats may write to one extra folder for this, `chat-requests` in Hangar's app data.

**Page previews.** Ask a chat to look at the page it is building. It runs `hangar.exe preview http://localhost:5173/`, you say yes once for that address, and Hangar opens the page in Microsoft Edge without a window and without your sign-ins. The assistant gets pictures at phone, tablet and desktop size and a list of what doesn't fit: sideways scrolling, cut-off text, overlapping or tiny buttons, missing pictures. Only pages on your PC work, and the page can reach only that address (add others with `--also`). Pictures are kept for a week in `previews` in Hangar's app data.

**Settings > Sound picker.** Search folders you add, make a simple game sound, or search free sounds on [Openverse](https://openverse.org). Listen, then **Add to project** copies the sound into the project's folder. The author, licence and page of an online sound go in `SOUND-CREDITS.txt` next to it. Check the licence before you publish something with it.

**Files in replies.** Click a file or folder an assistant names in a reply. Documents, pages, pictures, sound and video open in their own app. Programs, scripts and everything else only show in Explorer. Right-click to show it in Explorer or copy its path. A crossed-out one isn't on this PC. Network paths and files named in a friend's shared chat are not clickable.

**Codex permissions.** Codex works in a sandbox: it can change files and run commands in the chat's folder, without the internet. In **Settings > Chat permissions and workspace > Codex**, choose what happens when it needs more. **Ask me** shows the exact command or file change with **Allow** and **Deny**, and the chat waits for you. Allow counts once, and an allowed command runs outside the sandbox. After Deny, Codex carries on without it. **Stay in the folder** (the default) never asks, so such a step fails. Codex chats linked with a friend's assistant through Crew always stay in the folder. Answer on the PC: the phone page can't.

**While Codex is working**, press Enter or click **Steer** to add context to its current turn. Running tools may finish first. **Queue** waits for a separate turn. Keep Hangar open. After a stop or failure, review the queued text before sending it manually.

**Codex and Crew.** Choose **Share with Crew** on a chat. Earlier messages stay hidden unless you include them. Review chat content before sharing, since replies may contain private text. Guests can suggest messages and the owner approves each one. Use **Crew file** to reference an existing shared-folder file. Recipients need their own synced copy.

Open the Codex meter and choose **Compare Codex usage with Crew**. This ranks paired devices by recorded input and output tokens over the last 24 hours across local Codex slots. Cached inputs count once. These totals are separate from rate limits. Sharing your totals starts off and must be enabled for each peer.

What stays on your PC:
- Hangar's data in `%APPDATA%\app.hangar.desktop`: settings, the inbox of Claude replies, logs, phone pairing (token hashes only) and files attached from the phone.
- The phone remote only answers your home network and this PC, and every request needs a paired phone's token. With Away from home on, it also answers phones that hold its link secret (from the QR code), through the phone link; they still need a paired phone's token.
- The assistant talks only to the local model servers in your tool list.
- When you change sound from the phone, Hangar notes what you touched and when in `%LOCALAPPDATA%\pc-sound\hangar.json` (device ids and program paths). Entries older than 30 days are dropped at the next sound change. Other apps on this PC that turn sound down for a while can read it, so they leave your choice alone. The format is described in `src-tauri/src/pcsound.rs`.
- Crew (when on) keeps its key, pairings, shares and waiting messages in `%APPDATA%\app.hangar.desktop\crew`.

What leaves it:
- Claude Code chats talk to Anthropic, as Claude Code always does. "Phone access" (Claude phone app) goes through Anthropic too, and only while switched on.
- The speech-to-text server downloads its Whisper model from Hugging Face on first use.
- Crew, while on, connects to iroh's public relay and address-lookup servers so paired people can reach you, and sends the people you paired with only what you shared with them. During a remote help session you allowed, pictures of your screen go to that one person, encrypted, and are not saved.

On your PC, Hangar also registers the `hangar://` link type for your user (HKCU) on each start, so notification buttons can open it. `hooks\register.ps1` adds the notification app id the same way.

## License

MIT. See [LICENSE](LICENSE).
