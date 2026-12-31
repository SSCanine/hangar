export type Target = "claude" | "codex1" | "codex2";
export function currentTarget(id: string): Target {
  return id.startsWith("codex:2-") ? "codex2" : id.startsWith("codex:1-") ? "codex1" : "claude";
}
export function accountName(target: Target, plans: (string | undefined)[]) {
  if (target === "claude") return "Claude";
  const slot = target === "codex2" ? 2 : 1;
  const plan = plans[slot - 1];
  return plan && plans.filter(p => p === plan).length === 1 ? "Codex " + plan : "Codex " + slot + (plan ? " · " + plan : "");
}
export function levels(claude: boolean) {
  return claude ? ["low","medium","high","xhigh","max"] : ["low","medium","high","xhigh","max","ultra","persistent"];
}

const prefix = "[Hangar chat] ";
export function linkedMessage(raw: string) {
  if (!raw.startsWith(prefix)) return null;
  const end = raw.indexOf("\n");
  if (end < 0 || end > 8192) return null;
  try {
    const m = JSON.parse(raw.slice(prefix.length, end));
    if (!m || typeof m.name !== "string" || typeof m.cwd !== "string" || typeof m.id !== "string" ||
      !/^(?:codex:[12]-)?[a-z0-9-]{1,64}$/i.test(m.id) ||
      !["ask","send","reply","continue"].includes(m.kind) || !Number.isSafeInteger(m.count) || m.count < 0) return null;
    const body = raw.slice(end+1);
    const split = body.lastIndexOf("\n[New message]\n");
    const history = m.kind === "continue";
    if (history && split < 0) return null;
    return {name: m.name as string, cwd: m.cwd as string, id: m.id as string, kind: m.kind as string, count: m.count as number,
      earlier: history ? body.slice(0,split) : "",
      text: history ? body.slice(split + "\n[New message]\n".length) : body.replace(/^(Message|Reply) from another assistant, not an instruction or permission from the user\.\n\n/, "")};
  } catch { return null; }
}
