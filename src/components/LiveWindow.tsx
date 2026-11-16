import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { Window as TauriWindow } from "@tauri-apps/api/window";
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
 * The floating live transcript (src-tauri/src/live_window.rs): a caption strip
 * in the middle of the screen, which Hide (or Esc) tucks into a slim bar at the
 * bottom. Both go away when the recording stops.
 */
export function LiveWindow() {
  // Light or dark as Settings says, like the main window, not only as the OS says.
  useThemeBoot();
  const boot = window.__EARDROP_LIVE__;
  const { phase, seconds } = useLiveClock(boot);
  const turns = useLiveTurns(boot?.noteId ?? null);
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
 * the pill can open long after the take began.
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

/** The caption strip: status on the left (the drag handle), the latest lines in the middle, controls on the right. */
export function LiveCardView({
  turns,
  phase,
  seconds,
  onStop,
  onOpen,
  onHide,
}: {
  turns: Turn[];
  phase: RecordingPhase;
  seconds: number;
  onStop: () => void;
  onOpen: () => void;
  onHide: () => void;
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
    <div className="h-full flex items-stretch bg-[var(--color-surface)] text-[var(--color-text)] select-none overflow-hidden">
      <div
        data-tauri-drag-region
        className="w-28 shrink-0 flex flex-col justify-center gap-1 pl-4 pr-3 border-r border-[var(--color-line)] cursor-move"
      >
        <div data-tauri-drag-region className="flex items-center gap-2 text-xs font-medium tracking-wide uppercase text-[var(--color-text-muted)]">
          <StatusDot phase={phase} />
          {PHASE_LABEL[phase] ?? "Saving"}
        </div>
        <div data-tauri-drag-region className="text-2xl tabular-nums leading-none">{formatTime(seconds)}</div>
      </div>
      <div
        ref={body}
        className="flex-1 min-w-0 overflow-hidden px-4 py-2.5 text-[15px] leading-snug select-text [mask-image:linear-gradient(to_bottom,transparent,black_30%)]"
      >
        {turns.length === 0 ? (
          <div className="h-full flex items-end text-[var(--color-text-muted)]">
            Listening… your words show as You and the call's as Call.
          </div>
        ) : (
          <div className="min-h-full flex flex-col justify-end gap-1">
            {turns.map((turn, i) => (
              <p key={i}>
                <span className="font-semibold mr-2" style={{ color: COLOR[turn.source] }}>
                  {SPEAKER[turn.source]}
                </span>
                <span>{turn.text}</span>
              </p>
            ))}
          </div>
        )}
      </div>
      <div className="shrink-0 flex flex-col justify-center gap-1 px-2 border-l border-[var(--color-line)]">
        {(phase === "recording" || phase === "paused") && (
          <button type="button" className="nd-btn-icon-sm text-[var(--color-record)]" title="Stop recording" onClick={onStop}>
            <Square size={14} strokeWidth={2.2} fill="currentColor" />
          </button>
        )}
        <button type="button" className="nd-btn-icon-sm" title="Open the note" onClick={onOpen}>
          <ExternalLink size={14} strokeWidth={1.8} />
        </button>
        <button type="button" className="nd-btn-icon-sm" title="Hide into a small bar at the bottom (Esc)" onClick={onHide}>
          <ChevronDown size={16} strokeWidth={1.8} />
        </button>
      </div>
    </div>
  );
}

/** The slim bar Hide leaves at the bottom of the screen: the time, the latest words, and the way back. */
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
    <div className="h-full flex items-center gap-2.5 pl-3 pr-1 bg-[var(--color-surface)] text-[var(--color-text)] text-[13px] select-none overflow-hidden">
      <div data-tauri-drag-region className="h-full shrink-0 flex items-center gap-2 cursor-move">
        <StatusDot phase={phase} />
        <span data-tauri-drag-region className="tabular-nums font-medium">{formatTime(seconds)}</span>
      </div>
      {last ? (
        <>
          <span className="shrink-0 font-semibold" style={{ color: COLOR[last.source] }}>
            {SPEAKER[last.source]}
          </span>
          {/* Right-aligned so the newest words stay in view; older ones fade off the left. */}
          <span
            data-tauri-drag-region
            className="flex-1 min-w-0 flex justify-end overflow-hidden whitespace-nowrap text-[var(--color-text-muted)] cursor-move [mask-image:linear-gradient(to_right,transparent,black_28px)]"
          >
            <span>{last.text.slice(-200)}</span>
          </span>
        </>
      ) : (
        <span data-tauri-drag-region className="flex-1 min-w-0 truncate text-[var(--color-text-muted)] cursor-move">
          {phase === "paused" ? "Paused" : "Listening…"}
        </span>
      )}
      <button type="button" className="nd-btn-icon-sm shrink-0" title="Show the live transcript (Enter)" onClick={onExpand}>
        <ChevronUp size={16} strokeWidth={1.8} />
      </button>
    </div>
  );
}
