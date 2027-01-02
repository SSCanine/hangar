// Where a spoken message goes: what the Chats page tells voice.rs about the screen.
import type { ChatSession } from "./types";

/** The same words as `OnScreen` in src-tauri/src/voice.rs. */
export type OnScreen =
  | { kind: "elsewhere" }
  | { kind: "chat"; id: string; session_id: string; cwd: string; name: string }
  | { kind: "new_chat" }
  | { kind: "closed"; why: string };

type Chat = Pick<ChatSession, "id" | "session_id" | "cwd" | "name" | "kind">;

export function chatOnScreen(c: Chat, local: boolean): OnScreen {
  if (local) return { kind: "closed", why: "The voice key can't send to a local model chat. Use the Voice button in that chat, or open a Claude or Codex chat." };
  if (c.kind === "interactive") return { kind: "closed", why: "This chat runs in another window, so Hangar can't send to it." };
  return { kind: "chat", id: c.id, session_id: c.session_id ?? "", cwd: c.cwd, name: c.name ?? "" };
}

/** What you are looking at: the New chat page, the open chat (in a split view the pane you clicked
 *  last), a friend's chat, or nothing that takes a message. */
export function onScreen(s: { newChat: boolean; open?: Chat; friend: boolean; isLocal: (c: Chat) => boolean }): OnScreen {
  if (s.newChat) return { kind: "new_chat" };
  if (s.open) return chatOnScreen(s.open, s.isLocal(s.open));
  if (s.friend) return { kind: "closed", why: "This is a friend's chat. Type your message in it instead." };
  return { kind: "elsewhere" };
}
