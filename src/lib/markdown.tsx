import { DotCard } from "../components/DotCard";
import { readDotCard } from "./dotCore";
// Shared react-markdown options for Hangar's own window: links open in the default browser
// (see links.ts) instead of navigating Hangar away, and files on this PC open or show in Explorer
// (see localPaths.ts). Pass all of `md` to ReactMarkdown for the user's own assistants, and
// `mdShared` for text from other people, where a path names a file on their PC.
import type { AnchorHTMLAttributes, HTMLAttributes } from "react";
import { defaultUrlTransform, type Components, type Options } from "react-markdown";
import remarkGfm from "remark-gfm";
import { DuetCard } from "../components/DuetCard";
import { FileLink, PathChip } from "../components/PathChip";
import { api, errText } from "./api";
import { externalHref, localLinkPath } from "./links";
import { remarkLocalPaths } from "./localPaths";
import { useStore } from "./store";

function ExternalLink({ href, children, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { node?: unknown }) {
  const { node: _node, ...attrs } = rest;
  void _node;
  const target = externalHref(href);
  return (
    <a
      {...attrs}
      href={target ?? undefined}
      title={target ?? href}
      onClick={(e) => {
        e.preventDefault();
        if (target) void api.openUrl(target).catch((err) => useStore.getState().toast(errText(err), "bad"));
      }}
    >
      {children}
    </a>
  );
}

function OwnLink(props: AnchorHTMLAttributes<HTMLAnchorElement> & { node?: unknown }) {
  const path = localLinkPath(props.href);
  return path ? <FileLink path={path}>{props.children}</FileLink> : <ExternalLink {...props} />;
}

/** Spans come only from remarkLocalPaths (markdown has no span syntax and Hangar draws no raw HTML). */
function MdSpan({ children, ...rest }: HTMLAttributes<HTMLSpanElement> & { node?: unknown }) {
  const path = (rest as Record<string, unknown>)["data-hangar-path"];
  if (typeof path !== "string") return <span>{children}</span>;
  return <PathChip path={path} code={(rest as Record<string, unknown>)["data-hangar-code"] === "1"}>{children}</PathChip>;
}

type HastNode = { type?: string; tagName?: string; value?: string; properties?: { className?: unknown }; children?: HastNode[] };
const hastText = (n: HastNode): string => (n.type === "text" ? n.value ?? "" : (n.children ?? []).map(hastText).join(""));

/** A ```duet block is a task Claude suggests handing to Claude Duet: shown as a card (see DuetCard). */
function MdPre({ children, ...rest }: HTMLAttributes<HTMLPreElement> & { node?: unknown }) {
  const { node, ...attrs } = rest;
  const code = (node as HastNode | undefined)?.children?.find((c) => c.tagName === "code");
  const cls = code?.properties?.className;
  if (code && Array.isArray(cls) && cls.includes("language-dot") && readDotCard(hastText(code))) return <DotCard body={hastText(code)} />;
  if (code && Array.isArray(cls) && cls.includes("language-duet")) return <DuetCard body={hastText(code)} />;
  return <pre {...attrs}>{children}</pre>;
}

const own: Components = { a: OwnLink, span: MdSpan, pre: MdPre };

/** react-markdown drops an address it doesn't know, and reads `C:` as one: keep links to files. */
export const md: Options = {
  remarkPlugins: [remarkGfm, remarkLocalPaths],
  components: own,
  urlTransform: (url, key) => (key === "href" && localLinkPath(url) ? url : defaultUrlTransform(url)),
};

export const mdShared: Options = { remarkPlugins: [remarkGfm], components: { a: ExternalLink, pre: MdPre } };
