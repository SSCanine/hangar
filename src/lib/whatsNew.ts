// "What's new": Hangar's own changes in plain words, newest first. Written by hand with each change a
// person can notice. An id is never changed or used again: it marks how far someone has read.

export interface NewsItem {
  id: string;
  /** The day it went out, YYYY-MM-DD. */
  date: string;
  title: string;
  text: string;
}

export const NEWS: NewsItem[] = [
  {
    id: "gas-saving",
    date: "2027-01-02",
    title: "Gas saving, for when your limits run low",
    text: "Switch it on in New chat or the Claude usage panel. New chats then start on a smaller model with medium effort unless you pick one, and a long chat offers to go on in a fresh one from a short note. New chat also lets you pick the Claude model for one chat.",
  },
  {
    id: "voice-by-name",
    date: "2027-01-02",
    title: "Say which chat you mean",
    text: "With the voice hotkey, start with a chat's name: \"tell garden planner to add a day\". The pop-up shows the chat before it sends, and the stop key still holds it back. Turn it off in Settings > Voice hotkey.",
  },
  {
    id: "local-voice",
    date: "2027-01-02",
    title: "Talk with a local model",
    text: "Chats with a local model have the Voice button too. Talk, hear a short answer while it is being written, and talk over it to stop it. You can switch to a smaller model for quicker answers. Nothing leaves your PC.",
  },
  {
    id: "phone-alerts",
    date: "2027-01-02",
    title: "Alerts on your phone",
    text: "A phone paired with Away from home on can get an alert when a chat finishes or needs you. Turn it on per phone, on the phone page's PC tab. Alerts never show what was said, and quiet hours count. On iPhone it needs the Home Screen app.",
  },
  {
    id: "phone-view-only",
    date: "2027-01-02",
    title: "A phone that can only look",
    text: "In Settings, Phone remote, each paired phone has a View only switch. It can then read your chats, notes, tools and meters, but not send, start, stop or change anything, at home or away.",
  },
  {
    id: "codex-app-chats",
    date: "2027-01-02",
    title: "Read your chats from the Codex app",
    text: "At the bottom of the Chats list, Codex app and terminal lists the chats you had outside Hangar. Click one to read it. To write in it, open it in Codex.",
  },
  {
    id: "duet-board",
    date: "2027-01-02",
    title: "All your Duet cards in one list",
    text: "With Duet switched on in Settings, Chats has a Duet cards button. It lists the cards from every chat by where they stand. Open the chat a card is from, mark it done, or hide it.",
  },
  {
    id: "star-and-share",
    date: "2027-01-02",
    title: "Star chats, and start one with a friend",
    text: "Star a chat (the star at the top of it, or right-click) to keep it on top of the list, the board and the side panel. The star stays with the chat when it goes on as a new session. New chat also has Share with: pick Crew friends and they see the chat from your first message.",
  },
  {
    id: "tokens-page",
    date: "2027-01-02",
    title: "See what each project and chat used",
    text: "The Tokens page counts what your Claude and Codex chats used, for each project and each chat. Open it with Ctrl K or from the usage panel.",
  },
  {
    id: "search-all-chats",
    date: "2027-01-02",
    title: "Search everything said in your chats",
    text: "Search all chats on the Chats page (Ctrl Shift F there, or Ctrl K anywhere) finds a word in every Claude and Codex chat on this PC and opens the chat at that message. The Chats page also comes back where you left it, and Settings > Appearance can list your open chats in the side panel.",
  },
  {
    id: "notifications-page",
    date: "2027-01-02",
    title: "One page for everything that wants you",
    text: "Notifications lists finished and waiting chats, calendar reminders, Crew, tools that stopped and more. Pick a sound, volume, mute and Windows notification for each kind, set quiet hours, or go quiet for an hour. Codex chats and reminders can make a sound now too.",
  },
  {
    id: "google-calendar",
    date: "2027-01-02",
    title: "Your Google Calendar, read only",
    text: "Calendar > Connect Google walks you through a one-time setup with your own Google account. Your events then show next to the ones you add in Hangar. Nothing is written to Google.",
  },
  {
    id: "handoffs",
    date: "2027-01-02",
    title: "Go on with older work from a note",
    text: "Handoffs lists notes from folders you pick. Start fills in a new chat with the note, and you press send.",
  },
  {
    id: "picture-library",
    date: "2027-01-02",
    title: "A library for your pictures",
    text: "Settings > Pictures keeps the pictures you add. Crop them and use them for chats, projects, tools and themes. Animated ones keep moving.",
  },
  {
    id: "start-with-hangar",
    date: "2027-01-02",
    title: "Tools can start with Hangar",
    text: "Edit a tool and turn on Start with Hangar. It is off for every tool until you do. Stopping a Codex chat now also ends the background helpers it started.",
  },
  {
    id: "own-pictures",
    date: "2027-01-02",
    title: "Your own pictures for tools and themes",
    text: "Right-click a tool or a theme and choose Picture. It shows in the sidebar, on Home, on theme pages and in search, and stays on your PC.",
  },
  {
    id: "codex-close-paths",
    date: "2027-01-02",
    title: "Closing a Codex chat works more often",
    text: "Close and wipe used to refuse some Codex chats because Windows can write the same file path in two ways. Both are understood now.",
  },
  {
    id: "notes-in-tasks",
    date: "2027-01-01",
    title: "Notes moved into Tasks",
    text: "Notes is a tab of Tasks, and a note can become a task. To keep its own sidebar button, turn it on in Settings > Appearance. Voice messages are kept for 3 days and take far less room.",
  },
  {
    id: "voice-open-chat",
    date: "2027-01-01",
    title: "Voice goes to the chat you have open",
    text: "The voice hotkey sends to the chat on screen, Codex chats too. You can teach Hangar your keys, stop with F9, and send, edit or delete a recording that was cut off.",
  },
  {
    id: "phone-apps",
    date: "2027-01-01",
    title: "An Apps tab on your phone",
    text: "The phone page shows square tiles for the tools you allow it to open.",
  },
  {
    id: "codex-emails",
    date: "2026-12-31",
    title: "See which email each Codex account uses",
    text: "The account picker and the Codex usage panel show it, and tell you when both accounts are the same one.",
  },
  {
    id: "spoken-turns",
    date: "2026-12-31",
    title: "Spoken words appear in the chat",
    text: "In a voice call, both sides show up as messages while you talk. They are left out of shared chats.",
  },
  {
    id: "sound-picker-settings",
    date: "2026-12-31",
    title: "The sound picker is in Settings",
    text: "Find it there, or press Ctrl K and type Sound picker.",
  },
  {
    id: "calendar-handoffs",
    date: "2026-12-31",
    title: "A calendar, and chats that work together",
    text: "Add events and reminders on the new Calendar page. Continue a chat with another assistant, ask one chat a question from another, and set how much effort a chat puts in.",
  },
  {
    id: "read-aloud-answer",
    date: "2026-12-30",
    title: "Read aloud waits for the right answer",
    text: "After you speak to a busy chat, Hangar reads the answer to what you just said, not the reply before it.",
  },
];

/** What counts as read before anything was saved: all of it on a new install, nothing after an update. */
export const firstSeen = (usedBefore: boolean, news = NEWS) => (usedBefore ? "" : (news[0]?.id ?? ""));

export const hasNews = (seen: string, news = NEWS) => !!news.length && news[0].id !== seen;

/** The ids that came after `seen`. All of them when it isn't in the list (any more). */
export function unread(seen: string, news = NEWS): Set<string> {
  const at = news.findIndex((n) => n.id === seen);
  return new Set((at < 0 ? news : news.slice(0, at)).map((n) => n.id));
}
