// Words spoken to the New chat page. They land in its message box, and when that page was left before
// the words were ready, in what it will show next time.

let box: ((text: string) => boolean) | null = null;

/** The New chat page takes the words itself while it is there; false = they can't be seen right now. */
export function onVoiceDraft(take: (text: string) => boolean): () => void {
  box = take;
  return () => {
    if (box === take) box = null;
  };
}

export const withWords = (draft: string, words: string) => (draft.trim() ? `${draft}\n\n${words}` : words);

/** What was added to the box after `sent` was taken from it to start a chat. */
export const wordsSince = (now: string, sent: string) => (now.startsWith(sent) ? now.slice(sent.length).trim() : "");

/** Answers whether the words are on screen. They are never dropped. */
export function addVoiceDraft(words: string, saved: { read: () => string; write: (text: string) => void }): boolean {
  if (box) return box(words);
  saved.write(withWords(saved.read(), words));
  return false;
}
