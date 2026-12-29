import { useCallback, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { composerCore, type Board, type Host, type Target } from "../../packages/core/composer.mjs";
import { draftOf } from "./drafts";
import "./composer.css";

export const composer = composerCore();

export function recallMessage(e: KeyboardEvent<HTMLTextAreaElement>, key: string,
  set: (value: string) => void, attached: boolean, messages?: ReturnType<Host["messages"]>) {
  const box = e.currentTarget;
  const draft = draftOf(key);
  const value = composer.recall(e.nativeEvent, box, key, draft?.text ?? "",
    attached || !!draft?.files?.length, messages);
  if (value === undefined) return false;
  set(value);
  requestAnimationFrame(() => {
    if (box.isConnected && box.value === value) box.setSelectionRange(value.length, value.length);
  });
  return true;
}

// Keep the card mounted while the transcript refreshes and the draft changes.
export function usePlanner(key: string, options: {
  target: Target;
  messages?: ReturnType<Host["messages"]> | null;
  blocked: boolean;
  send: Host["send"];
  planned: Host["planned"];
}) {
  const [enabled, setEnabled] = useState(false);
  const active = useRef<Board | null>(null);
  const latest = useRef(options);
  useLayoutEffect(() => { latest.current = options; });
  const mount = useCallback((node: HTMLDivElement | null) => {
    if (!node) { active.current?.dispose(); active.current = null; return; }
    const mounted = composer.board(node, key, {
      mode: setEnabled,
      current: () => active.current === mounted,
      target: () => latest.current.target,
      blocked: () => latest.current.blocked,
      messages: () => latest.current.messages ?? [],
      planned: text => latest.current.planned(text),
      stop: runId => invoke<boolean>("stop_plan", { runId }),
      ask: request => invoke<string>("chat_plan", { request }),
      send: (text, original) => latest.current.send(text, original),
    });
    active.current = mounted;
  }, [key]);
  useLayoutEffect(() => { active.current?.refresh(); }, [options.messages]);
  return {
    enabled,
    card: <div ref={mount} className="plan-card" />,
    intercept(text: string) {
      if (!active.current?.enabled()) return false;
      void active.current.plan(text);
      return true;
    },
  };
}
