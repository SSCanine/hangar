import { test } from "node:test";
import assert from "node:assert/strict";
import { addVoiceDraft, onVoiceDraft, withWords, wordsSince } from "../src/lib/voiceDraft.ts";

test("words for a new chat are never lost when its page was left", () => {
  let draft = "Fix the footer";
  const saved = { read: () => draft, write: (t: string) => void (draft = t) };
  assert.equal(addVoiceDraft("and the header", saved), false);
  assert.equal(draft, "Fix the footer\n\nand the header");
  const shown: string[] = [];
  const off = onVoiceDraft((t) => (shown.push(t), true));
  assert.equal(addVoiceDraft("more", saved), true);
  assert.deepEqual([shown, draft], [["more"], "Fix the footer\n\nand the header"]);
  // A page that comes after takes over, and the old one leaving doesn't take that away.
  const off2 = onVoiceDraft((t) => (shown.push("2" + t), true));
  off();
  addVoiceDraft("x", saved);
  assert.deepEqual(shown, ["more", "2x"]);
  off2();
  assert.equal(withWords("  ", "hi"), "hi");
  // Said while the chat was starting: it stays for the next one.
  assert.equal(wordsSince("Fix it\n\nand that", "Fix it"), "and that");
  assert.equal(wordsSince("Fix it", "Fix it"), "");
  assert.equal(wordsSince("something else", "Fix it"), "");
});
