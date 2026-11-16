import { useEffect, useRef, useState } from "react";
import { emitTo } from "@tauri-apps/api/event";
import { Window as TauriWindow, getCurrentWindow } from "@tauri-apps/api/window";
import { ExternalLink, Square, X } from "lucide-react";
import { ipc, onRecordingStatus, onTranscriptReplaced, type RecordingPhase } from "../lib/ipc";
import { formatTime } from "../lib/captureClock";
import { useThemeBoot } from "../lib/theme";

declare global {
  interface Window {
    __EARDROP_LIVE_NOTE__?: string;
  }
}

const PHASE_LABEL: Partial<Record<RecordingPhase, string>> = {
  recording: "Recording",
  paused: "Paused",
  stopping: "Finishing the transcript…",
  diarizing: "Saving…",
};

/** Keep the floating card light on a long meeting: only the tail is drawn. */
const TAIL_CHARS = 1500;

/**
 * The floating live transcript (src-tauri/src/live_window.rs): the note being
 * recorded, its words as they arrive, and the controls a meeting needs without
 * leaving the call.
 */
export function LiveWindow() {
  // Light or dark as Settings says, like the main window, not only as the OS says.
  useThemeBoot();
  const noteId = window.__EARDROP_LIVE_NOTE__ ?? null;
  const [phase, setPhase] = useState<RecordingPhase>("recording");
  const [text, setText] = useState("");
  const [seconds, setSeconds] = useState(0);
  const body = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!noteId) return;
    let cancelled = false;
    const unlisten: (() => void)[] = [];
    // listen() can resolve after a StrictMode remount tore this effect down.
    const keep = (u: () => void) => (cancelled ? u() : unlisten.push(u));
    ipc
      .getNote(noteId)
      .then((note) => !cancelled && setText(note.transcript))
      .catch(() => {});
    onTranscriptReplaced((e) => {
      if (e.noteId === noteId) setText(e.text);
    }).then(keep);
    onRecordingStatus((s) => {
      if (s.noteId === noteId) setPhase(s.phase);
    }).then(keep);
    return () => {
      cancelled = true;
      unlisten.forEach((u) => u());
    };
  }, [noteId]);

  useEffect(() => {
    if (phase !== "recording") return;
    const t = window.setInterval(() => setSeconds((s) => s + 1), 1000);
    return () => window.clearInterval(t);
  }, [phase]);

  useEffect(() => {
    if (body.current) body.current.scrollTop = body.current.scrollHeight;
  }, [text]);

  async function openNote() {
    const main = await TauriWindow.getByLabel("main");
    await main?.unminimize();
    await main?.show();
    await main?.setFocus();
    if (noteId) await emitTo("main", "open_note", noteId);
  }

  const live = phase === "recording" || phase === "paused";
  const tail = text.length > TAIL_CHARS ? "…" + text.slice(-TAIL_CHARS) : text;

  return (
    <div className="h-screen flex flex-col bg-[var(--color-surface)] text-[var(--color-text)] border border-[var(--color-line)] text-sm select-none">
      <div data-tauri-drag-region className="flex items-center gap-2 px-3 h-10 border-b border-[var(--color-line)] cursor-move">
        <span
          className={`w-2 h-2 rounded-full ${phase === "recording" ? "bg-[var(--color-record)] animate-pulse" : "bg-[var(--color-text-muted)]"}`}
        />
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
        <button type="button" className="nd-btn-icon-sm" title="Hide until the next recording" onClick={() => void getCurrentWindow().hide()}>
          <X size={14} strokeWidth={1.8} />
        </button>
      </div>
      <div ref={body} className="flex-1 overflow-y-auto px-3 py-2 leading-relaxed select-text">
        {tail ? tail : <span className="text-[var(--color-text-muted)]">Listening… the first words appear a second after someone pauses.</span>}
      </div>
    </div>
  );
}
