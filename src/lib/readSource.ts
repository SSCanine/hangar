// The chat behind a reply that is being read aloud, as the title bar's "Reading" chip opens it.

export interface ChatRef {
  id: string;
  session_id?: string;
  name?: string;
  cwd?: string;
}

export function chatToOpen(m: { session_id?: string; title?: string; cwd?: string }): ChatRef | undefined {
  if (!m.session_id) return undefined;
  return { id: m.session_id.slice(0, 8), session_id: m.session_id, name: m.title, cwd: m.cwd };
}
