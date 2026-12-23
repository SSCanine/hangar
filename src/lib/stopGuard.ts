// Stop kills whatever listens on a tool's port. When another tool on the same port is
// marked not safe to stop, the listener may be that one, so Stop asks first (the Rust
// side, `tools::stop_needs_yes`, refuses without a yes).
// Only `import type` here: tests/stopGuard.test.ts runs this file straight under Node.
import type { Tool } from "./types";

const folder = (t: Tool) => (t.start?.cwd ?? "").replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();

const sameServer = (a: Tool, b: Tool) =>
  !!a.start && !!b.start && folder(a) === folder(b) && a.start.cmd.length === b.start.cmd.length && a.start.cmd.every((x, i) => x === b.start!.cmd[i]);

/** Another tool on `tool`'s port that is marked not safe to stop and isn't the same server
 *  (a port-mate with the same start command in the same folder is the same server). */
export function unsafePortMate(tool: Tool, all: Tool[]): Tool | undefined {
  if (tool.port == null) return undefined;
  return all.find((t) => t.id !== tool.id && t.port === tool.port && !t.stoppable && !sameServer(t, tool));
}
