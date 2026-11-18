import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Mic } from "lucide-react";
import { ipc, onMeetingDetected, onMeetingStart } from "../lib/ipc";
import { recordInNewNote } from "../lib/shortcuts";
import { useRecordingStore } from "../lib/store";

/**
 * The window's half of meeting detection (src-tauri/src/meeting.rs, which also
 * posts the notifications): offers to record when a call takes the microphone,
 * and to stop when it lets go during a recording. It never records unasked.
 */
export function MeetingBanner() {
  const navigate = useNavigate();
  const phase = useRecordingStore((s) => s.status.phase);
  const [app, setApp] = useState<string | null>(null);
  const [ended, setEnded] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const last = useRef<string | null>(null);

  useEffect(() => {
    async function startIfIdle() {
      const { status } = useRecordingStore.getState();
      if (status.phase !== "idle" || status.noteId !== null) return;
      try {
        await recordInNewNote(navigate);
      } catch (e) {
        useRecordingStore.getState().pushError({ noteId: null, message: String(e) });
      }
    }
    let cancelled = false;
    const unlisten: (() => void)[] = [];
    // listen() can resolve after a StrictMode remount tore this effect down.
    const keep = (u: () => void) => (cancelled ? u() : unlisten.push(u));
    onMeetingDetected((next) => {
      setEnded(next === null ? last.current : null);
      last.current = next;
      setApp(next);
      setDismissed(false);
    }).then(keep);
    onMeetingStart(startIfIdle).then(keep);
    return () => {
      cancelled = true;
      unlisten.forEach((u) => u());
    };
  }, [navigate]);

  const recording = phase === "recording" || phase === "paused";
  let offer: { text: string; action: string; run: () => void } | null = null;
  if (!dismissed && app && phase === "idle") {
    offer = {
      text: `${app} is using the microphone.`,
      action: "Start recording",
      run: () => {
        setDismissed(true);
        void recordInNewNote(navigate).catch((e) =>
          useRecordingStore.getState().pushError({ noteId: null, message: String(e) }),
        );
      },
    };
  } else if (!dismissed && ended && recording) {
    offer = {
      text: `${ended} let go of the microphone. Meeting over?`,
      action: "Stop recording",
      run: () => {
        setDismissed(true);
        void ipc.recordingStop();
      },
    };
  }
  // On Linux the floating prompt asks instead (src-tauri/src/meeting_prompt.rs):
  // this banner only showed when Eardrop's own window was in front.
  if (!offer || navigator.userAgent.includes("Linux")) return null;

  return (
    <div
      role="status"
      className="no-drag fixed top-3 left-1/2 -translate-x-1/2 z-[60] flex items-center gap-3 px-4 py-2.5 rounded-lg bg-[var(--color-surface)] border border-[var(--color-line)] shadow-md text-sm text-[var(--color-text)]"
    >
      <Mic size={16} strokeWidth={1.8} className="text-[var(--color-record)] shrink-0" />
      <div>
        <div className="font-medium">{app ? "Meeting detected" : "Meeting ended"}</div>
        <div className="text-[var(--color-text-muted)]">{offer.text}</div>
      </div>
      <button type="button" className="nd-btn nd-btn-primary" onClick={offer.run}>
        {offer.action}
      </button>
      <button type="button" className="nd-btn" onClick={() => setDismissed(true)}>
        Not now
      </button>
    </div>
  );
}
