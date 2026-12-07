import { test } from "node:test";
import assert from "node:assert/strict";
import { attachBlock, baseName, isImage, shownName, splitAttached } from "../src/lib/attachText.ts";

test("no files leaves the message as typed (trimmed)", () => {
  assert.equal(attachBlock("  hello \n", []), "hello");
});

test("files go after the text in the phone page's block", () => {
  assert.equal(attachBlock("look at these", ["C:\\a b\\x.png", "D:\\y.mp4"]), "look at these\n\nAttached files:\n- C:\\a b\\x.png\n- D:\\y.mp4");
});

test("files alone still make a message", () => {
  assert.equal(attachBlock("   ", ["C:\\x.png"]), "Attached files:\n- C:\\x.png");
});

test("names and image check", () => {
  assert.equal(baseName("C:\\Users\\me\\paste-1.png"), "paste-1.png");
  assert.equal(baseName("D:/Projects/notes.md"), "notes.md");
  assert.equal(baseName("C:\\folder\\"), "folder");
  assert.ok(isImage("x.JPG") && isImage("a.webp") && !isImage("a.mp4"));
});

test("a sent message splits back into its text and files", () => {
  const files = ["C:\\a b\\x.png", "D:\\y.mp4"];
  assert.deepEqual(splitAttached(attachBlock("look at these", files)), { text: "look at these", files });
  assert.deepEqual(splitAttached(attachBlock("", files) + "\n"), { text: "", files });
  assert.deepEqual(splitAttached("line one\n\nline two"), { text: "line one\n\nline two", files: [] });
});

test("text that only looks like an attachment block is left alone", () => {
  for (const t of ["see Attached files:\n- C:\\x.png", "Attached files:\n- C:\\x.png\nand more text", "Attached files:", "Attached files:\n-"]) {
    assert.deepEqual(splitAttached(t), { text: t, files: [] }, t);
  }
});

test("an upload's id is left off the name that is shown", () => {
  assert.equal(shownName("C:\\data\\uploads\\2026-12-01\\1a2b3c4d-IMG_0042.jpg"), "IMG_0042.jpg");
  assert.equal(shownName("C:\\pics\\paste-101112-123.png"), "paste-101112-123.png");
});
