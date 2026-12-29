interface Line { role: string; text: string }
export interface Target { engine: string; cwd: string; account: string; model?: string }
export interface Host {
  mode?(on: boolean): void;
  current(): boolean;
  blocked(): boolean;
  messages(): Line[];
  target(): Target;
  stop(runId: string): Promise<boolean>;
  ask(request: Target & { run_id: string; prompt: string }): Promise<string>;
  send(message: string, original: string): Promise<string | void>;
  planned(text: string): void;
}
export interface Board {
  enabled(): boolean;
  plan(text: string): Promise<boolean | undefined>;
  refresh(): void;
  dispose(): void;
}
export function composerCore(): {
  board(root: HTMLElement, key: string, host: Host): Board;
  move(from: string, to: string): void;
  remember(key: string, text: string): void;
  edited(box: HTMLTextAreaElement): void;
  recall(event: KeyboardEvent, box: HTMLTextAreaElement, key: string, saved: string,
    attached: boolean, messages?: Line[]): string | undefined;
};
