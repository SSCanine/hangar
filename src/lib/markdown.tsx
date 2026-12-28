import { DotCard } from "../components/DotCard";
import { readDotCard } from "./dotCore";
// Shared react-markdown options for Hangar's own window: links open in the default browser
// (see links.ts) instead of navigating Hangar away.
import type { AnchorHTMLAttributes, HTMLAttributes } from "react";
import type { Components } from "react-markdown";
import { DuetCard } from "../components/DuetCard";
import { api, errText } from "./api";
import { externalHref } from "./links";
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

export const mdComponents: Components = { a: ExternalLink, pre: MdPre };
