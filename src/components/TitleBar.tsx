import { getCurrentWindow } from "@tauri-apps/api/window";
import { Activity, Bell, Bot, Minus, PanelLeftClose, PanelLeftOpen, Search, Square, X } from "lucide-react";
import clsx from "clsx";
import { inTauri } from "../lib/api";
import { useStore } from "../lib/store";
import { CodexMeter } from "./CodexMeter";
import { LED_COLOR } from "./LedMeter";
import { GbOf, MeterBox, MeterCell, toneAt } from "./MiniMeter";
import "./meterBar.css";
import { ClaudeMeter } from "./ClaudeMeter";
import { ReadingNow, useReading } from "./Reading";
import { RoomBell } from "./RoomAlerts";

const gb = (mb: number, digits = 1) => (mb / 1024).toFixed(digits);

/** This PC: CPU and RAM in one box, GPU load and VRAM in the next. Click a reading to see what's
 *  using it. The GPU box stays in place when nvidia-smi gives no reading, with the reason on hover,
 *  so a broken reading shows as "--" instead of the meter vanishing. */
function SystemMeters() {
  const gpu = useStore((s) => s.gpu);
  const gpuErr = useStore((s) => s.gpuErr);
  const sys = useStore((s) => s.sys);
  const panel = useStore((s) => s.procPanel);
  const set = useStore((s) => s.set);
  const toggle = (m: "cpu" | "ram" | "gpu") => () => set({ procPanel: panel === m ? null : m });
  const click = "\nClick to see what's using it";

  const ram = sys && sys.mem_total > 0 ? (sys.mem_used / sys.mem_total) * 100 : null;
  const vram = gpu && gpu.mem_total > 0 ? (gpu.mem_used / gpu.mem_total) * 100 : null;
  const showGpu = !!gpu || (!!gpuErr && !gpuErr.startsWith("nvidia-smi not available"));
  const gpuStale = !gpu || !!gpuErr;
  const noReading = gpuErr ? `No GPU reading: ${gpuErr}` : "Reading the GPU";
  const lastSeen = gpu && gpuErr ? `${noReading}\nLast reading:\n` : "";
  const gpuTip = gpu
    ? `${lastSeen}${gpu.name}\nLoad ${gpu.util}%  ${gpu.temp}°C  ${gpu.power.toFixed(0)} W`
    : noReading;
  const vramTip = gpu
    ? `${lastSeen}VRAM ${gb(gpu.mem_used)} of ${gb(gpu.mem_total)} GB in use, ${gb(Math.max(0, gpu.mem_total - gpu.mem_used))} GB free`
    : noReading;
  const hot = gpu ? toneAt(gpu.temp, 80, 85) : null;

  return (
    <div data-advanced className="flex items-center gap-2 shrink-0">
      <MeterBox>
        <MeterCell
          label="CPU"
          value={sys ? `${Math.round(sys.cpu)}%` : "--"}
          pct={sys?.cpu ?? 0}
          color={LED_COLOR.cpu}
          tone={toneAt(sys?.cpu, 75, 90)}
          dim={!sys}
          active={panel === "cpu"}
          onClick={toggle("cpu")}
          title={sys ? `CPU load ${sys.cpu.toFixed(1)}% across ${sys.threads} threads${click}` : "Reading the CPU"}
        />
        <MeterCell
          label="RAM"
          width={88}
          value={sys && sys.mem_total > 0 ? <GbOf used={sys.mem_used} total={sys.mem_total} /> : "--"}
          pct={ram ?? 0}
          color={LED_COLOR.ram}
          tone={toneAt(ram, 80, 92)}
          dim={ram === null}
          active={panel === "ram"}
          onClick={toggle("ram")}
          title={
            sys && sys.mem_total > 0
              ? `RAM ${gb(sys.mem_used)} of ${gb(sys.mem_total)} GB in use\nCommit ${gb(sys.commit_used)} of ${gb(sys.commit_total)} GB (RAM + pagefile)${click}`
              : "Reading RAM"
          }
        />
      </MeterBox>
      {showGpu && <MeterBox>
        <MeterCell
          label="GPU"
          value={gpu ? `${gpu.util}%` : "--"}
          pct={gpu?.util ?? 0}
          color={LED_COLOR.gpu}
          tone={gpuStale ? null : hot}
          dim={gpuStale}
          active={panel === "gpu"}
          onClick={toggle("gpu")}
          title={`${gpuTip}${click}`}
        />
        <MeterCell
          label="VRAM"
          width={92}
          value={gpu && gpu.mem_total > 0 ? <GbOf used={gpu.mem_used} total={gpu.mem_total} /> : "--"}
          pct={vram ?? 0}
          color={LED_COLOR.vram}
          tone={gpuStale ? null : toneAt(vram, 85, 95)}
          dim={gpuStale}
          active={panel === "gpu"}
          onClick={toggle("gpu")}
          title={`${vramTip}${click}`}
        />
      </MeterBox>}
    </div>
  );
}

function SystemButton() {
  const onPage = useStore((s) => s.view.type === "system");
  const go = useStore((s) => s.go);
  return (
    <button
      data-advanced
      onClick={() => go({ type: "system" })}
      title="System: every meter, graph and drive in one place"
      className={clsx("flex items-center gap-1.5 h-7 px-2.5 rounded-lg text-[13px] border transition-colors", onPage ? "bg-raise text-moon border-faint/60" : "border-line text-dim hover:text-moon")}
    >
      <Activity size={15} /> <span className="hidden min-[1600px]:inline">System</span>
    </button>
  );
}

function InboxBell() {
  const unread = useStore((s) => s.inbox.filter((m) => m.at > s.inboxSeenAt).length);
  const waiting = useStore((s) => s.inbox.some((m) => m.at > s.inboxSeenAt && m.kind === "waiting"));
  const open = useStore((s) => s.inboxOpen);
  const set = useStore((s) => s.set);
  return (
    <button
      onClick={() => set({ inboxOpen: !open })}
      title={unread ? `${unread} new message${unread === 1 ? "" : "s"} from Claude` : "Messages from Claude"}
      className={clsx("relative w-8 h-7 grid place-items-center rounded-lg transition-colors", open ? "bg-raise text-moon" : "text-dim hover:text-moon hover:bg-raise/60")}
    >
      <Bell size={16} className={clsx(unread > 0 && "text-gold")} />
      {unread > 0 && (
        <span className={clsx("absolute -top-1 -right-1 min-w-[17px] h-[17px] px-1 rounded-full text-[10.5px] font-semibold grid place-items-center num", waiting ? "bg-warn text-night" : "bg-gold text-night")}>
          {unread > 99 ? "99+" : unread}
        </span>
      )}
    </button>
  );
}

export function TitleBar() {
  const isReading = useReading((r) => r.key !== null);
  const set = useStore((s) => s.set);
  const dockOpen = useStore((s) => s.dockOpen);
  const railOpen = useStore((s) => s.railOpen);
  const win = inTauri ? getCurrentWindow() : null;

  return (
    <header
      data-tauri-drag-region
      className="meter-header border-b border-line bg-panel/60 shrink-0"
    >
      <div data-tauri-drag-region className={clsx("meter-strip h-11 flex items-center", isReading && "is-reading")}>
      <div data-tauri-drag-region className="bar-brand flex items-center gap-2.5 shrink-0">
        <img src="/hangar-mark.png" alt="" className="w-5 h-5 pointer-events-none" />
        <span data-tauri-drag-region className="font-semibold tracking-tight text-[15px]">Hangar</span>
        <button
          onClick={() => set({ railOpen: !railOpen })}
          title={railOpen ? "Hide the side panel (Ctrl B)" : "Show the side panel (Ctrl B)"}
          className="w-7 h-7 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise transition-colors"
        >
          {railOpen ? <PanelLeftClose size={16} /> : <PanelLeftOpen size={16} />}
        </button>
      </div>

      <button
        onClick={() => set({ paletteOpen: true })}
        aria-label="Find a tool, project or action" title="Find a tool, project or action (Ctrl K)"
        className="bar-search flex items-center gap-2 h-7 w-[min(400px,28vw)] min-w-0 px-3 rounded-lg bg-night/70 border border-line text-faint hover:text-dim hover:border-faint/60 transition-colors"
      >
        <Search size={14} className="shrink-0" />
        <span className="flex-1 text-left text-[13px] truncate whitespace-nowrap">Find a tool, project or action</span>
        <kbd data-advanced className="text-[11px] text-faint">Ctrl K</kbd>
      </button>

      <div className="bar-reading contents"><ReadingNow /></div>

      <div data-tauri-drag-region className="flex-1 h-full" />
      <ClaudeMeter />
      <CodexMeter />
      {/* The header is full on a narrower window: the meters make room while something is read aloud. */}
      <div className="bar-system">
        <SystemMeters />
      </div>
      <SystemButton />

      <RoomBell />
      <InboxBell />

      <button
        onClick={() => set({ dockOpen: !dockOpen })}
        title="Assistant (Ctrl J)"
        className={clsx(
          "flex items-center gap-1.5 h-7 px-2.5 rounded-lg text-[13px] border transition-colors",
          dockOpen ? "bg-gold text-night border-gold" : "border-line text-dim hover:text-moon",
        )}
      >
        <Bot size={15} /> <span className="hidden min-[1600px]:inline">Assistant</span>
      </button>

      <div className="bar-window flex h-full shrink-0">
        <button aria-label="Minimize" onClick={() => win?.minimize()} className="w-11 grid place-items-center text-dim hover:bg-raise">
          <Minus size={15} />
        </button>
        <button aria-label="Maximize" onClick={() => win?.toggleMaximize()} className="w-11 grid place-items-center text-dim hover:bg-raise">
          <Square size={12} />
        </button>
        <button aria-label="Close" onClick={() => win?.close()} className="w-11 grid place-items-center text-dim hover:bg-[#c42b3c] hover:text-white">
          <X size={16} />
        </button>
      </div>
      </div>
    </header>
  );
}
