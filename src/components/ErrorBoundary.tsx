// Catches a render error anywhere below it, so one broken panel shows the error and a way back
// instead of a blank window.

import { Component, type ErrorInfo, type ReactNode } from "react";

type State = { error: Error | null; stack: string };

export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, stack: "" };

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Render error:", error, info.componentStack);
    this.setState({ stack: info.componentStack ?? "" });
  }

  render() {
    const { error, stack } = this.state;
    if (!error) return this.props.children;
    const details = `${error.name}: ${error.message}\n${stack.trim()}`;
    return (
      <div className="h-full grid place-items-center p-8 bg-night text-moon">
        <div className="max-w-xl w-full rounded-2xl border border-line bg-panel p-6 space-y-4">
          <h1 className="text-[20px] font-semibold">Something on this screen broke</h1>
          <p className="text-[13.5px] text-dim">Nothing was lost: your chats and tools keep running. Try again, or reload the window.</p>
          <pre className="max-h-56 overflow-auto rounded-lg bg-night border border-line p-3 text-[11.5px] text-dim whitespace-pre-wrap selectable">{details}</pre>
          <div className="flex gap-2">
            <button className="h-9 px-4 rounded-lg bg-gold text-night font-medium" onClick={() => this.setState({ error: null, stack: "" })}>
              Try again
            </button>
            <button className="h-9 px-4 rounded-lg bg-raise hover:text-gold" onClick={() => window.location.reload()}>
              Reload
            </button>
            <button className="h-9 px-4 rounded-lg text-dim hover:text-moon" onClick={() => void navigator.clipboard?.writeText(details)}>
              Copy error
            </button>
          </div>
        </div>
      </div>
    );
  }
}
