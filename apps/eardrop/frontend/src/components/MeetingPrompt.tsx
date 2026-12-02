import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Mic } from "lucide-react";
import { useThemeBoot } from "../lib/theme";

/** What src-tauri/src/meeting_prompt.rs tells the window before its first render. */
export type MeetingBoot = { ask: "start" | "stop"; app: string };

declare global {
  interface Window {
    __EARDROP_MEETING__?: MeetingBoot;
  }
}

const GLASS = "bg-[color-mix(in_srgb,var(--color-surface)_85%,transparent)]";

/**
 * The meeting prompt as its own small window, at the top of the screen in use
 * (src-tauri/src/meeting_prompt.rs): record the call that just took the
 * microphone, or stop when it let go.
 */
export function MeetingPrompt() {
  useThemeBoot();
  useEffect(() => {
    document.documentElement.style.background = "transparent";
    document.body.style.background = "transparent";
  }, []);
  const boot = window.__EARDROP_MEETING__;
  if (!boot) return null;
  const start = boot.ask === "start";
  return (
    <div
      onMouseDown={(e) => {
        if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
        e.preventDefault();
        void getCurrentWindow().startDragging();
      }}
      className={`h-screen flex items-center gap-3 pl-4 pr-2.5 ${GLASS} text-[var(--color-text)] text-sm rounded-xl border border-[var(--color-line)] select-none cursor-move`}
    >
      <Mic size={16} strokeWidth={1.8} className="shrink-0 text-[var(--color-record)]" />
      <div className="flex-1 min-w-0 leading-tight">
        <div className="font-medium">{start ? "Meeting detected" : "Meeting ended"}</div>
        <div className="truncate text-[var(--color-text-muted)]">
          {start ? `${boot.app} is using the microphone.` : `${boot.app} let go of the microphone.`}
        </div>
      </div>
      <button
        type="button"
        className="nd-btn nd-btn-primary shrink-0"
        onClick={() => void invoke("meeting_prompt_answer", { ask: boot.ask })}
      >
        {start ? "Start recording" : "Stop recording"}
      </button>
      <button type="button" className="nd-btn shrink-0" onClick={() => void invoke("meeting_prompt_dismiss")}>
        Not now
      </button>
    </div>
  );
}
