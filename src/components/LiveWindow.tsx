import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { Window as TauriWindow, getCurrentWindow } from "@tauri-apps/api/window";
import { ChevronDown, ChevronUp, ExternalLink, Square } from "lucide-react";
import { ipc, onRecordingStatus, type RecordingPhase } from "../lib/ipc";
import { formatTime } from "../lib/captureClock";
import { useThemeBoot } from "../lib/theme";

type Clock = { activeSince: number | null; activeAccumMs: number };

/** What src-tauri/src/live_window.rs tells each window before its first render. */
export type LiveBoot = {
  view: "card" | "pill";
  noteId: string | null;
  phase: RecordingPhase;
  clock: Clock;
};

declare global {
  interface Window {
    __EARDROP_LIVE__?: LiveBoot;
  }
}

type Source = "mic" | "sys";
type LiveLine = { noteId: string; source: Source; startMs: number; text: string };
export type Turn = { source: Source; text: string };

// Which stream a line came from is known as it arrives; who on the call said
// it is only known once the pass after stop has heard the whole call.
const SPEAKER: Record<Source, string> = { mic: "You", sys: "Call" };
const COLOR: Record<Source, string> = { mic: "var(--color-success)", sys: "var(--color-interactive)" };

const PHASE_LABEL: Partial<Record<RecordingPhase, string>> = {
  recording: "Recording",
  paused: "Paused",
};

/** The windows are see-through: what is behind the box and the bar shows through. */
const GLASS = "bg-[color-mix(in_srgb,var(--color-surface)_72%,transparent)]";

/** Keep the windows light on a long meeting: only the latest turns are kept. */
const MAX_TURNS = 40;

/** Consecutive lines from one stream read as one turn. */
export function addLine(turns: Turn[], line: Turn): Turn[] {
  const last = turns[turns.length - 1];
  const next =
    last?.source === line.source
      ? [...turns.slice(0, -1), { source: last.source, text: `${last.text} ${line.text}` }]
      : [...turns, { source: line.source, text: line.text }];
  return next.slice(-MAX_TURNS);
}

/**
 * Moves the window from anywhere on it but its buttons. Tauri's own drag
 * region answers only on the exact element marked, and maximizes on a double
 * click, which a floating box must not do.
 */
function dragFromAnywhere(e: React.MouseEvent) {
  if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
  e.preventDefault();
  void getCurrentWindow().startDragging();
}

/**
 * The floating live transcript (src-tauri/src/live_window.rs): a see-through
 * box in the middle of the screen that can be dragged and resized, which Hide
 * (or Esc) shrinks to a small bar at the bottom. Both go away when the
 * recording stops.
 */
export function LiveWindow() {
  // Light or dark as Settings says, like the main window, not only as the OS says.
  useThemeBoot();
  const boot = window.__EARDROP_LIVE__;
  const { phase, seconds } = useLiveClock(boot);
  const turns = useLiveTurns(boot?.noteId ?? null);
  useEffect(() => {
    // The app's stylesheet paints the page; here the window itself is the glass.
    document.documentElement.style.background = "transparent";
    document.body.style.background = "transparent";
  }, []);
  if (!boot) return null;
  return (
    <div className="h-screen">
      {boot.view === "pill" ? (
        <LivePillView phase={phase} seconds={seconds} last={turns[turns.length - 1]} onExpand={expand} />
      ) : (
        <LiveCardView
          turns={turns}
          phase={phase}
          seconds={seconds}
          onStop={() => void ipc.recordingStop()}
          onOpen={() => void openNote(boot.noteId)}
          onHide={collapse}
          onResize={() => void getCurrentWindow().startResizeDragging("SouthEast")}
        />
      )}
    </div>
  );
}

function collapse() {
  void invoke("live_window_collapse");
}

function expand() {
  void invoke("live_window_expand");
}

async function openNote(noteId: string | null) {
  const main = await TauriWindow.getByLabel("main");
  await main?.unminimize();
  await main?.show();
  await main?.setFocus();
  if (noteId) await emitTo("main", "open_note", noteId);
}

/**
 * The take's phase and recording time, followed from recording_status as the
 * main window's store follows it. The starting point comes from Rust, because
 * the bar can open long after the take began.
 */
function useLiveClock(boot: LiveBoot | undefined) {
  const noteId = boot?.noteId ?? null;
  const [phase, setPhase] = useState<RecordingPhase>(boot?.phase ?? "recording");
  const [clock, setClock] = useState<Clock>(boot?.clock ?? { activeSince: null, activeAccumMs: 0 });
  const [, tick] = useState(0);

  useEffect(() => {
    if (!noteId) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    onRecordingStatus((s) => {
      if (s.noteId !== noteId) return;
      setPhase(s.phase);
      setClock((c) => {
        const now = Date.now();
        if (s.phase === "recording") return c.activeSince === null ? { ...c, activeSince: now } : c;
        if (s.phase === "starting" || c.activeSince === null) return c;
        return { activeSince: null, activeAccumMs: c.activeAccumMs + now - c.activeSince };
      });
    }).then((u) => (cancelled ? u() : (unlisten = u)));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [noteId]);

  useEffect(() => {
    if (clock.activeSince === null) return;
    const t = window.setInterval(() => tick((n) => n + 1), 500);
    return () => window.clearInterval(t);
  }, [clock.activeSince]);

  const ms = clock.activeAccumMs + (clock.activeSince !== null ? Date.now() - clock.activeSince : 0);
  return { phase, seconds: Math.floor(ms / 1000) };
}

/** The take's lines as turns. Each window keeps its own copy from the moment it opens. */
function useLiveTurns(noteId: string | null) {
  const [turns, setTurns] = useState<Turn[]>([]);
  useEffect(() => {
    if (!noteId) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    listen<LiveLine>("live_line", (e) => {
      if (e.payload.noteId === noteId) setTurns((t) => addLine(t, e.payload));
    }).then((u) => (cancelled ? u() : (unlisten = u)));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [noteId]);
  return turns;
}

function StatusDot({ phase }: { phase: RecordingPhase }) {
  return (
    <span
      className={`w-2 h-2 shrink-0 rounded-full ${
        phase === "recording" ? "bg-[var(--color-record)] animate-pulse" : "bg-[var(--color-text-muted)]"
      }`}
    />
  );
}

/** The box: status and controls on top, the latest turns below, a grip to resize it. */
export function LiveCardView({
  turns,
  phase,
  seconds,
  onStop,
  onOpen,
  onHide,
  onResize,
}: {
  turns: Turn[];
  phase: RecordingPhase;
  seconds: number;
  onStop: () => void;
  onOpen: () => void;
  onHide: () => void;
  onResize: () => void;
}) {
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (body.current) body.current.scrollTop = body.current.scrollHeight;
  }, [turns]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onHide();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onHide]);

  return (
    <div
      onMouseDown={dragFromAnywhere}
      className={`relative h-full flex flex-col ${GLASS} text-[var(--color-text)] rounded-xl border border-[var(--color-line)] select-none overflow-hidden cursor-move`}
    >
      <div className="shrink-0 flex items-center gap-2 pl-3.5 pr-1.5 h-10 border-b border-[var(--color-line)]">
        <StatusDot phase={phase} />
        <span className="text-xs font-medium tracking-wide uppercase text-[var(--color-text-muted)]">
          {PHASE_LABEL[phase] ?? "Saving"}
        </span>
        <span className="text-sm tabular-nums">{formatTime(seconds)}</span>
        <span className="flex-1" />
        {(phase === "recording" || phase === "paused") && (
          <button type="button" className="nd-btn-icon-sm text-[var(--color-record)]" title="Stop recording" onClick={onStop}>
            <Square size={13} strokeWidth={2.2} fill="currentColor" />
          </button>
        )}
        <button type="button" className="nd-btn-icon-sm" title="Open the note" onClick={onOpen}>
          <ExternalLink size={14} strokeWidth={1.8} />
        </button>
        <button type="button" className="nd-btn-icon-sm" title="Hide into a small bar at the bottom (Esc)" onClick={onHide}>
          <ChevronDown size={16} strokeWidth={1.8} />
        </button>
      </div>
      <div
        ref={body}
        className="flex-1 min-h-0 overflow-hidden px-3.5 pt-2 pb-4 text-[15px] leading-snug [mask-image:linear-gradient(to_bottom,transparent,black_18%)]"
      >
        {turns.length === 0 ? (
          <div className="h-full flex items-end text-[var(--color-text-muted)]">
            Listening… your words show as You and the call's as Call.
          </div>
        ) : (
          <div className="min-h-full flex flex-col justify-end gap-2.5">
            {turns.map((turn, i) => (
              <div key={i}>
                <div className="text-xs font-semibold" style={{ color: COLOR[turn.source] }}>
                  {SPEAKER[turn.source]}
                </div>
                <p>{turn.text}</p>
              </div>
            ))}
          </div>
        )}
      </div>
      <button
        type="button"
        aria-label="Resize"
        title="Drag to resize"
        onMouseDown={(e) => {
          e.preventDefault();
          onResize();
        }}
        className="absolute right-0 bottom-0 w-4 h-4 cursor-se-resize text-[var(--color-text-muted)]"
      >
        <svg viewBox="0 0 16 16" className="w-full h-full" aria-hidden="true">
          <path d="M14 6 6 14M14 10l-4 4" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
        </svg>
      </button>
    </div>
  );
}

/** The small bar Hide leaves at the bottom of the screen: the time, the latest words, and the way back. */
export function LivePillView({
  phase,
  seconds,
  last,
  onExpand,
}: {
  phase: RecordingPhase;
  seconds: number;
  last?: Turn;
  onExpand: () => void;
}) {
  useEffect(() => {
    // A focused button clicks itself on Enter or Space; only the bar's own keys land here.
    const onKey = (e: KeyboardEvent) =>
      !(e.target instanceof HTMLButtonElement) && (e.key === "Enter" || e.key === " ") && onExpand();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onExpand]);

  return (
    <div
      onMouseDown={dragFromAnywhere}
      className={`h-full flex items-center gap-2 pl-2.5 pr-0.5 ${GLASS} text-[var(--color-text)] text-xs rounded-full border border-[var(--color-line)] select-none overflow-hidden cursor-move`}
    >
      <StatusDot phase={phase} />
      <span className="shrink-0 tabular-nums font-medium">{formatTime(seconds)}</span>
      {last ? (
        <>
          <span className="shrink-0 font-semibold" style={{ color: COLOR[last.source] }}>
            {SPEAKER[last.source]}
          </span>
          {/* Right-aligned so the newest words stay in view; older ones fade off the left. */}
          <span className="flex-1 min-w-0 flex justify-end overflow-hidden whitespace-nowrap text-[var(--color-text-muted)] [mask-image:linear-gradient(to_right,transparent,black_20px)]">
            <span>{last.text.slice(-200)}</span>
          </span>
        </>
      ) : (
        <span className="flex-1 min-w-0 truncate text-[var(--color-text-muted)]">
          {phase === "paused" ? "Paused" : "Listening…"}
        </span>
      )}
      <button type="button" className="nd-btn-icon-sm shrink-0" title="Show the live transcript (Enter)" onClick={onExpand}>
        <ChevronUp size={15} strokeWidth={1.8} />
      </button>
    </div>
  );
}
