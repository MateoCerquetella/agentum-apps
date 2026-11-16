import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { Window as TauriWindow } from "@tauri-apps/api/window";
import { ExternalLink, Maximize2, Minus, Square } from "lucide-react";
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
  stopping: "Finishing the transcript…",
  diarizing: "Saving…",
};

/** Keep the card light on a long meeting: only the latest turns are drawn. */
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
 * The floating live transcript (src-tauri/src/live_window.rs). The card sits in
 * the middle of the screen with the words as they arrive; Hide tucks it into a
 * pill at the bottom that brings it back.
 */
export function LiveWindow() {
  // Light or dark as Settings says, like the main window, not only as the OS says.
  useThemeBoot();
  const boot = window.__EARDROP_LIVE__;
  const { phase, seconds } = useLiveClock(boot);
  if (!boot) return null;
  return boot.view === "pill" ? (
    <LivePill phase={phase} seconds={seconds} />
  ) : (
    <LiveCard noteId={boot.noteId} phase={phase} seconds={seconds} />
  );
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

function StatusDot({ phase }: { phase: RecordingPhase }) {
  return (
    <span
      className={`w-2 h-2 shrink-0 rounded-full ${
        phase === "recording" ? "bg-[var(--color-record)] animate-pulse" : "bg-[var(--color-text-muted)]"
      }`}
    />
  );
}

function LiveCard({ noteId, phase, seconds }: { noteId: string | null; phase: RecordingPhase; seconds: number }) {
  const [turns, setTurns] = useState<Turn[]>([]);
  const body = useRef<HTMLDivElement>(null);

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

  useEffect(() => {
    if (body.current) body.current.scrollTop = body.current.scrollHeight;
  }, [turns]);

  async function openNote() {
    const main = await TauriWindow.getByLabel("main");
    await main?.unminimize();
    await main?.show();
    await main?.setFocus();
    if (noteId) await emitTo("main", "open_note", noteId);
  }

  const live = phase === "recording" || phase === "paused";

  return (
    <div className="h-screen flex flex-col bg-[var(--color-surface)] text-[var(--color-text)] border border-[var(--color-line)] text-sm select-none">
      <div data-tauri-drag-region className="flex items-center gap-2 px-3 h-10 border-b border-[var(--color-line)] cursor-move">
        <StatusDot phase={phase} />
        <span data-tauri-drag-region className="font-medium">{PHASE_LABEL[phase] ?? "Saved"}</span>
        <span data-tauri-drag-region className="tabular-nums text-[var(--color-text-muted)]">{formatTime(seconds)}</span>
        <span data-tauri-drag-region className="flex-1" />
        {live && (
          <button type="button" className="nd-btn-icon-sm" title="Stop recording" onClick={() => void ipc.recordingStop()}>
            <Square size={14} strokeWidth={2} />
          </button>
        )}
        <button type="button" className="nd-btn-icon-sm" title="Open the note" onClick={() => void openNote()}>
          <ExternalLink size={14} strokeWidth={1.8} />
        </button>
        <button
          type="button"
          className="nd-btn-icon-sm"
          title="Hide into a small bar at the bottom"
          onClick={() => void invoke("live_window_collapse")}
        >
          <Minus size={14} strokeWidth={1.8} />
        </button>
      </div>
      <div ref={body} className="flex-1 overflow-y-auto px-3 py-2 leading-relaxed select-text">
        {turns.length === 0 ? (
          <span className="text-[var(--color-text-muted)]">
            Listening… Your words show as You and the call's as Call. The people on the call get their names when you
            stop.
          </span>
        ) : (
          turns.map((turn, i) => (
            <div key={i} className="mb-2">
              <div className="flex items-center gap-1.5 text-xs font-medium">
                <span className="w-1.5 h-1.5 rounded-full" style={{ background: COLOR[turn.source] }} />
                {SPEAKER[turn.source]}
              </div>
              <p>{turn.text}</p>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function LivePill({ phase, seconds }: { phase: RecordingPhase; seconds: number }) {
  return (
    <div className="h-screen flex items-center gap-2 pl-3 pr-1.5 bg-[var(--color-surface)] text-[var(--color-text)] border border-[var(--color-line)] text-sm select-none">
      <div data-tauri-drag-region className="flex-1 h-full flex items-center gap-2 cursor-move">
        <StatusDot phase={phase} />
        <span data-tauri-drag-region className="font-medium truncate">{PHASE_LABEL[phase] ?? "Saved"}</span>
        <span data-tauri-drag-region className="tabular-nums text-[var(--color-text-muted)]">{formatTime(seconds)}</span>
      </div>
      <button
        type="button"
        className="nd-btn-icon-sm"
        title="Show the live transcript"
        onClick={() => void invoke("live_window_expand")}
      >
        <Maximize2 size={14} strokeWidth={1.8} />
      </button>
    </div>
  );
}
