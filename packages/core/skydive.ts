import { invoke } from "@tauri-apps/api/core";

type MicOwner = { id: string; session: string; close(): void };
export const conversation: { current?: MicOwner } = {};

export function inVoice(id?: string) {
  const owner = conversation.current;
  return !!id && (owner?.id === id || owner?.session === id);
}

let opening = false;

// Every shortcut opens the same independent app. Release the chat mic first
// so a spoken desktop command cannot also be sent into a conversation.
export async function openSkydive() {
  if (opening) return;
  opening = true;
  try {
    conversation.current?.close();
    await invoke("launch_skydive");
  } finally {
    opening = false;
  }
}
