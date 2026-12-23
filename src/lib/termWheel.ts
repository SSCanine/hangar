/** On a full-screen page that doesn't ask for the mouse, xterm.js turns the wheel into Up and Down
 *  keys. In Claude's message box those bring back earlier prompts, so the wheel does nothing there. */
export const wheelTypesArrows = (buffer: "normal" | "alternate", mouse: string) => buffer === "alternate" && mouse === "none";
