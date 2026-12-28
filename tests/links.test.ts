// Run: npm test (Node's own test runner; Node 22.18+ runs .ts files directly).
import { test } from "node:test";
import assert from "node:assert/strict";
import { externalHref, localLinkPath } from "../src/lib/links.ts";

test("web and mail links go to the browser", () => {
  assert.equal(externalHref("https://example.com/a?b=1"), "https://example.com/a?b=1");
  assert.equal(externalHref("http://127.0.0.1:4321/"), "http://127.0.0.1:4321/");
  assert.equal(externalHref("mailto:a@example.com"), "mailto:a@example.com");
});

test("everything else is not followed", () => {
  for (const href of [undefined, null, "", "docs/x.md", "/x", "#top", "javascript:alert(1)", "file:///C:/Windows/System32/calc.exe", "ms-settings:", "search-ms:query=x", "hangar://chat/x"]) {
    assert.equal(externalHref(href), null, String(href));
  }
});

test("links to files on this PC become paths, with the line number left out", () => {
  const cases: [string, string][] = [
    ["C:/work/a.md", "C:/work/a.md"],
    ["/C:/work/a.md", "C:/work/a.md"],
    ["D:%5Cwork%5Cnew%20plan.md", "D:\\work\\new plan.md"],
    ["file:///C:/work/a%20b.pdf", "C:/work/a b.pdf"],
    ["C:/work/a.ts:42", "C:/work/a.ts"],
    ["C:/work/a.ts:42:7", "C:/work/a.ts"],
    ["C:/work/a.ts#L42", "C:/work/a.ts"],
    ["C:/work/a.ts#L42-L50", "C:/work/a.ts"],
    ["C:/work/100%.txt", "C:/work/100%.txt"],
    ["C:/work/", "C:/work/"],
  ];
  for (const [href, path] of cases) assert.equal(localLinkPath(href), path, href);
});

test("network shares, streams, relative and web addresses are not local files", () => {
  for (const href of [undefined, null, "", "docs/a.md", "#top", "c:", "C:x", "https://example.com/C:/x", "file:docs/a", "file://server/share/a", "//server/share/a", "\\\\server\\share\\a", "%5C%5Cserver%5Cshare", "C:/a.txt:hidden", "C:/a.txt::$DATA", "C:/a%22 /b", "C:/a%0Ab", "javascript:alert(1)", "ms-settings:"]) {
    assert.equal(localLinkPath(href), null, String(href));
  }
});
