import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { Window as TauriWindow, getCurrentWindow } from "@tauri-apps/api/window";
import { ChevronDown, ChevronUp, ExternalLink, Square, X } from "lucide-react";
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
/** A line of the take, and the remembered person its voice matched, if any (voices.rs). */
export type Line = { key: string; source: Source; text: string; name?: string };
export type Turn = { source: Source; text: string; name?: string };
/** Action items and decisions the local model has found so far (live_notes.rs). */
export type LiveNotes = { actions: string[]; decisions: string[] };
const NO_NOTES: LiveNotes = { actions: [], decisions: [] };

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

/** Keep the windows light on a long meeting: only the latest turns are drawn. */
const MAX_TURNS = 40;
const MAX_LINES = 300;

/** Consecutive lines of one voice read as one turn; a name, once known, splits them by person. */
export function toTurns(lines: Line[]): Turn[] {
  const turns: Turn[] = [];
  for (const line of lines) {
    const last = turns[turns.length - 1];
    if (last && last.source === line.source && last.name === line.name) last.text = `${last.text} ${line.text}`;
    else turns.push({ source: line.source, text: line.text, name: line.name });
  }
  return turns.slice(-MAX_TURNS);
}

const lineKey = (source: Source, startMs: number) => `${source}:${startMs}`;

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
 * box in the middle of the screen that can be dragged and resized. Hide (or
 * Esc) tucks it into a small tab at the bottom centre; ✕ puts it away until
 * the note or the tray asks for it again. Both go away when the recording stops.
 */
export function LiveWindow() {
  // Light or dark as Settings says, like the main window, not only as the OS says.
  useThemeBoot();
  const boot = window.__EARDROP_LIVE__;
  const { phase, seconds } = useLiveClock(boot);
  const { turns, notes } = useLive(boot?.noteId ?? null);
  useEffect(() => {
    // The app's stylesheet paints the page; here the window itself is the glass.
    document.documentElement.style.background = "transparent";
    document.body.style.background = "transparent";
  }, []);
  if (!boot) return null;
  return (
    <div className="h-screen">
      {boot.view === "pill" ? (
        <LivePillView phase={phase} seconds={seconds} onExpand={expand} />
      ) : (
        <LiveCardView
          turns={turns}
          notes={notes}
          phase={phase}
          seconds={seconds}
          onStop={() => void ipc.recordingStop()}
          onOpen={() => void openNote(boot.noteId)}
          onHide={collapse}
          onClose={() => void invoke("live_window_close")}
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

/**
 * The take's lines as turns, named where a voice matched someone the user has
 * named, and the action items found so far. Each window keeps its own copy
 * from the moment it opens.
 */
function useLive(noteId: string | null) {
  const [lines, setLines] = useState<Line[]>([]);
  const [notes, setNotes] = useState<LiveNotes>(NO_NOTES);
  // A name can only follow its line, but events from two tasks may cross.
  const early = useRef(new Map<string, string>());
  useEffect(() => {
    if (!noteId) return;
    let cancelled = false;
    const unlisten: (() => void)[] = [];
    const keep = (u: () => void) => (cancelled ? u() : unlisten.push(u));
    listen<LiveLine>("live_line", (e) => {
      if (e.payload.noteId !== noteId) return;
      const key = lineKey(e.payload.source, e.payload.startMs);
      const name = early.current.get(key);
      early.current.delete(key);
      setLines((ls) => [...ls, { key, source: e.payload.source, text: e.payload.text, name }].slice(-MAX_LINES));
    }).then(keep);
    listen<{ noteId: string; source: Source; startMs: number; name: string }>("live_speaker", (e) => {
      if (e.payload.noteId !== noteId) return;
      const key = lineKey(e.payload.source, e.payload.startMs);
      setLines((ls) => {
        if (!ls.some((l) => l.key === key)) early.current.set(key, e.payload.name);
        return ls.map((l) => (l.key === key ? { ...l, name: e.payload.name } : l));
      });
    }).then(keep);
    listen<{ noteId: string } & LiveNotes>("live_notes", (e) => {
      if (e.payload.noteId === noteId) setNotes({ actions: e.payload.actions, decisions: e.payload.decisions });
    }).then(keep);
    return () => {
      cancelled = true;
      unlisten.forEach((u) => u());
    };
  }, [noteId]);
  return { turns: toTurns(lines), notes };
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
  notes = NO_NOTES,
  phase,
  seconds,
  onStop,
  onOpen,
  onHide,
  onClose,
  onResize,
}: {
  turns: Turn[];
  notes?: LiveNotes;
  phase: RecordingPhase;
  seconds: number;
  onStop: () => void;
  onOpen: () => void;
  onHide: () => void;
  onClose: () => void;
  onResize: () => void;
}) {
  const body = useRef<HTMLDivElement>(null);
  const [notesOpen, setNotesOpen] = useState(true);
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
        <button type="button" className="nd-btn-icon-sm" title="Hide into a small tab at the bottom (Esc)" onClick={onHide}>
          <ChevronDown size={16} strokeWidth={1.8} />
        </button>
        <button
          type="button"
          className="nd-btn-icon-sm"
          title="Close (show it again from the note or the tray)"
          onClick={onClose}
        >
          <X size={15} strokeWidth={1.8} />
        </button>
      </div>
      {(notes.actions.length > 0 || notes.decisions.length > 0) && (
        <div className="shrink-0 max-h-[45%] overflow-y-auto px-3.5 py-1.5 border-b border-[var(--color-line)] text-[13px] leading-snug">
          <button
            type="button"
            className="text-xs font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
            onClick={() => setNotesOpen((o) => !o)}
          >
            {[
              notes.actions.length && `${notes.actions.length} action item${notes.actions.length === 1 ? "" : "s"}`,
              notes.decisions.length && `${notes.decisions.length} decision${notes.decisions.length === 1 ? "" : "s"}`,
            ]
              .filter(Boolean)
              .join(" · ")}{" "}
            {notesOpen ? "▾" : "▸"}
          </button>
          {notesOpen && (
            <div className="mt-1 flex flex-col gap-1">
              {notes.actions.map((item, i) => (
                <div key={`a${i}`} className="flex gap-1.5">
                  <span className="text-[var(--color-success)]">☐</span>
                  {item}
                </div>
              ))}
              {notes.decisions.map((item, i) => (
                <div key={`d${i}`} className="flex gap-1.5">
                  <span className="text-[var(--color-interactive)]">◆</span>
                  {item}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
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
                  {turn.name ?? SPEAKER[turn.source]}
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

/**
 * The tab Hide leaves at the bottom centre of the screen, flush with its edge
 * so only a little of it shows: whether it is recording, for how long, and the
 * way back to the box.
 */
export function LivePillView({
  phase,
  seconds,
  onExpand,
}: {
  phase: RecordingPhase;
  seconds: number;
  onExpand: () => void;
}) {
  useEffect(() => {
    // A focused button clicks itself on Enter or Space; only the tab's own keys land here.
    const onKey = (e: KeyboardEvent) =>
      !(e.target instanceof HTMLButtonElement) && (e.key === "Enter" || e.key === " ") && onExpand();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onExpand]);

  return (
    <button
      type="button"
      title="Show the live transcript (Enter)"
      onClick={onExpand}
      className={`w-full h-full flex items-center justify-center gap-1.5 ${GLASS} text-[var(--color-text)] text-[11px] leading-none rounded-t-lg border border-b-0 border-[var(--color-line)] select-none cursor-pointer`}
    >
      <StatusDot phase={phase} />
      <span className="tabular-nums font-medium">{formatTime(seconds)}</span>
      <ChevronUp size={12} strokeWidth={2} className="text-[var(--color-text-muted)]" />
    </button>
  );
}
