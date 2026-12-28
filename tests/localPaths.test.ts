// Run: npm test (Node's own test runner; Node 22.18+ runs .ts files directly).
import { test } from "node:test";
import assert from "node:assert/strict";
import { canOpenFile, findLocalPaths, remarkLocalPaths, wholePath } from "../src/lib/localPaths.ts";

const r = String.raw;
const paths = (t: string) => findLocalPaths(t).map((h) => h.path);

test("finds drive paths in running text, without the punctuation around them", () => {
  assert.deepEqual(paths(r`Wrote D:\work\plan-2.md for you`), [r`D:\work\plan-2.md`]);
  assert.deepEqual(paths("Forward slashes too: C:/work/src/App.tsx."), ["C:/work/src/App.tsx"]);
  assert.deepEqual(paths(r`Two: C:\a\b.txt and D:\c\d.txt, done!`), [r`C:\a\b.txt`, r`D:\c\d.txt`]);
  assert.deepEqual(paths(r`(see C:\a\x.md)`), [r`C:\a\x.md`]);
  assert.deepEqual(paths(r`C:\a\file(1).md is kept whole`), [r`C:\a\file(1).md`]);
  assert.deepEqual(paths(r`Run "C:\Program Files\x\y.txt" now`), [r`C:\Program Files\x\y.txt`]);
  assert.deepEqual(paths(r`Unicode C:\日本\é.txt ok`), [r`C:\日本\é.txt`]);
});

test("network paths, web addresses, regexes and parts of words are left alone", () => {
  for (const t of [r`\\server\share\x.md`, r`"\\server\My Share\x.md"`, "//server/share", "https://example.com/a and http://127.0.0.1:4321/", "file:///C:/a/b.txt", r`/^[a-zA-Z]:[\\/]/`, "ratio 4:3, a:b, C: drive", r`abcC:\x and x.C:\z`, r`\\?\C:\long`]) {
    assert.deepEqual(paths(t), [], t);
  }
});

test("a code span counts only when all of it is one path", () => {
  assert.equal(wholePath(r`C:\a b\c.md`), r`C:\a b\c.md`);
  assert.equal(wholePath(r`"C:\Program Files\x"`), r`C:\Program Files\x`);
  for (const no of [r`cd C:\x`, r`C:\tool.exe --flag`, r`C:\a.exe /S`, r`C:\a && del b`, r`\\server\share`, "npm test", ""]) assert.equal(wholePath(no), null, no);
});

test("programs and scripts never open from a chat", () => {
  for (const ok of ["a.md", "a.HTML", "b.PNG", "c.pdf", "d.wav"]) assert.ok(canOpenFile(ok), ok);
  for (const no of ["a.exe", "a.bat", "a.ps1", "a.lnk", "a.js", "a.vbs", "a.md.exe", "a"]) assert.ok(!canOpenFile(no), no);
});

test("the plugin swaps paths for chips and leaves links and code blocks alone", () => {
  const src = r`See C:\work\_old\a.md and [x](C:/b.md)`;
  const at = src.indexOf("[x]");
  const tree = {
    type: "root",
    children: [
      {
        type: "paragraph",
        children: [
          // Markdown ate the backslash before the underscore; the chip gets the path as written.
          { type: "text", value: r`See C:\work_old\a.md and `, position: { start: { offset: 0 }, end: { offset: at } } },
          { type: "link", children: [{ type: "text", value: r`C:\b.md` }] },
          { type: "inlineCode", value: r`C:\work\b c.md` },
          { type: "inlineCode", value: "npm test" },
        ],
      },
    ],
  };
  remarkLocalPaths()(tree, { value: src });
  const kids = tree.children[0].children as unknown as { type: string; data?: { hProperties: Record<string, unknown> } }[];
  assert.deepEqual(kids.map((k) => k.type), ["text", "hangarPath", "text", "link", "hangarPath", "inlineCode"]);
  assert.equal(kids[1].data?.hProperties.dataHangarPath, r`C:\work\_old\a.md`);
  assert.equal(kids[4].data?.hProperties.dataHangarPath, r`C:\work\b c.md`);
});
