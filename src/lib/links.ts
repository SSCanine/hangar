// Links inside rendered markdown (assistant replies, inbox, chats). Hangar's window has
// no address bar or back button, so a plain <a> click would replace Hangar with the linked page
// until a restart. Web and mail links go to the default browser instead; a file on
// this PC opens or shows in Explorer (see localLinkPath); anything else (relative paths, network
// shares, custom schemes) is not followed.
// No imports: tests/links.test.ts runs this file straight under Node.

/** The link to hand to the default browser, or null when it should not be followed. */
export function externalHref(href: string | undefined | null): string | null {
  if (!href) return null;
  let u: URL;
  try {
    u = new URL(href);
  } catch {
    return null; // relative: nothing sensible to open from inside Hangar
  }
  return u.protocol === "http:" || u.protocol === "https:" || u.protocol === "mailto:" ? u.href : null;
}

/** The file or folder on this PC that a markdown link points at, as a Windows path; null for
 *  anything else. Assistants write `C:/a/b.md`, `/C:/a/b.md`, `file:///C:/a/b.md`, and often a line
 *  number after it (`b.ts:42`, `b.ts#L42`), which is left out. Network shares are not followed:
 *  only looking one up already signs this PC in to that server. */
export function localLinkPath(href: string | undefined | null): string | null {
  if (!href) return null;
  let p = href.trim();
  try {
    p = decodeURI(p);
  } catch {
    // A stray "%" in a file name: keep it as written.
  }
  p = p
    .replace(/^file:/i, "")
    .replace(/^\/{1,3}(?=[a-z]:)/i, "")
    .replace(/#L\d+(?:C\d+)?(?:-L?\d+(?:C\d+)?)?$/i, "")
    .replace(/(?::\d+){1,2}(?:-\d+)?$/, "");
  // One colon only, after the drive letter: "a.txt:x" is a hidden stream, not a file.
  return /^[a-z]:[\\/][^:*?"<>|\0-\x1f]*$/i.test(p) ? p : null;
}
