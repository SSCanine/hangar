// How a ```duet block is read and what Duet is told, for the desktop's cards (src/lib/duetCore.ts) and
// the phone page, which has this file built in. No framework, no storage.
export function duetCore() {
  /** The Google Drive folder Duet is asked to save results in. */
  const INBOX_FOLDER = "Duet Inbox";

  /** FNV-1a 32-bit, as 6 base-36 characters. */
  function duetId(text) {
    let h = 0x811c9dc5;
    for (let i = 0; i < text.length; i++) {
      h ^= text.charCodeAt(i);
      h = Math.imul(h, 0x01000193) >>> 0;
    }
    return h.toString(36).padStart(7, "0").slice(-6);
  }

  /** Reads a ```duet block body: optional `title:`, `why:` and `account:` header lines, then the prompt. */
  function parseDuet(body) {
    const lines = body.replace(/\r\n/g, "\n").split("\n");
    const head = { title: "", why: "", account: "" };
    let i = 0;
    for (; i < lines.length; i++) {
      const m = /^\s*(title|why|account)\s*:\s*(.*)$/i.exec(lines[i]);
      if (!m) break;
      head[m[1].toLowerCase()] = m[2].trim();
    }
    const prompt = lines.slice(i).join("\n").trim();
    if (!prompt) return null;
    const title = head.title || prompt.split("\n")[0].replace(/[#*_`>]/g, "").trim().slice(0, 60);
    return { id: duetId(prompt), title, why: head.why, account: head.account, prompt };
  }

  const tag = (t) => `[Duet ${t.id}]`;

  const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();

  /** The account named by `want` (label or email), if it is one of yours. */
  function findAccount(accounts, want) {
    if (!want.trim()) return null;
    return accounts.find((a) => same(a.email, want) || same(a.label, want)) ?? null;
  }

  /** Which account a card starts on: the one it names, else your default, else your only one. */
  function accountFor(t, s) {
    return findAccount(s.accounts, t.account) ?? findAccount(s.accounts, s.default) ?? (s.accounts.length === 1 ? s.accounts[0] : null);
  }

  const who = (a) => (a.label && !same(a.label, a.email) ? `${a.email} (${a.label})` : a.email);

  /** Standing rule on every hand-off: Duet writes emails and messages, you send them yourself. */
  const NO_SEND =
    "Never send email, texts or messages on my behalf, from Gmail or anywhere else, and don't reply to anyone for me. When the task calls for an email or message, write it out in full (To, Subject, body) in your reply and in the result, ready for me to copy and send myself. Reading my mail, for example to watch for a reply, is fine.";

  /** What goes on the clipboard: the prompt, which account to work in, and where to leave the result. */
  function duetMessage(t, account) {
    const lines = [t.prompt, "", "---", NO_SEND];
    if (account) {
      lines.push(
        `Use only my Google account ${who(account)} for this task: read, draft and save in that account, and don't use any other account I have connected. Any email you write is for me to send from ${account.email}.`,
      );
    }
    lines.push(
      `When you finish, save your complete result as a Google Doc titled "${tag(t)} ${t.title}" in a Google Drive folder named "${INBOX_FOLDER}"${account ? ` in ${account.email}` : ""} (create the folder if it is missing). Put everything in it: findings, the full text of any emails or messages you wrote, links and sources, written so another Claude can pick the work up without asking you anything.`,
      `If you can't write to Google Drive, save the result as an unsent Gmail draft${account ? ` in ${account.email}` : ""} addressed to me with the subject "${tag(t)} ${t.title}" instead. Never send it.`,
      "Then tell me in one line that it is ready.",
    );
    return lines.join("\n");
  }

  return { INBOX_FOLDER, duetId, parseDuet, tag, same, findAccount, accountFor, duetMessage };
}
