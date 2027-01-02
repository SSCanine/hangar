export interface Account { label: string; email: string }
export interface Task {
  /** Short stable id from the prompt text, so the same card keeps its id across re-renders. */
  id: string;
  title: string;
  /** One line on why Duet suits it (optional). */
  why: string;
  /** The account the task names (label or email), as written; "" when it names none. */
  account: string;
  prompt: string;
}
export function duetCore(): {
  INBOX_FOLDER: string;
  duetId(text: string): string;
  parseDuet(body: string): Task | null;
  tag(t: Pick<Task, "id">): string;
  same(a: string, b: string): boolean;
  findAccount(accounts: Account[], want: string): Account | null;
  accountFor(t: Task, s: { accounts: Account[]; default: string }): Account | null;
  duetMessage(t: Task, account: Account | null): string;
};
