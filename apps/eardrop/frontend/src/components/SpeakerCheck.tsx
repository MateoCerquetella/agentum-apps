import { useEffect, useMemo, useState } from "react";
import { Users, X } from "lucide-react";
import { extractSpeakerLabels } from "../lib/speakers";

// After a call, the speaker strip is easy to miss. This banner says what it is
// for once per unresolved voice: naming a `Speaker N` teaches the voice memory,
// so the next call with that person arrives already labelled.
const KEY_PREFIX = "eardrop.speakerCheck.";

function readDismissed(key: string): string[] {
  try {
    const raw = localStorage.getItem(key);
    const value = raw ? (JSON.parse(raw) as unknown) : [];
    return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
  } catch {
    return [];
  }
}

function writeDismissed(key: string, labels: string[]): void {
  try {
    localStorage.setItem(key, JSON.stringify(labels));
  } catch {
    // A disabled store only means the banner can return next launch.
  }
}

export function SpeakerCheck({
  noteId,
  transcript,
  readOnly,
}: {
  noteId: string;
  transcript: string;
  readOnly?: boolean;
}) {
  const labels = useMemo(() => extractSpeakerLabels(transcript), [transcript]);
  const unresolved = useMemo(() => labels.filter((label) => /^Speaker \d+$/.test(label)), [labels]);
  const key = `${KEY_PREFIX}${noteId}`;
  const unresolvedKey = unresolved.join("|");
  const [dismissed, setDismissed] = useState<string[]>(() => readDismissed(key));

  useEffect(() => {
    setDismissed(readDismissed(key));
  }, [key, unresolvedKey]);

  const fresh = unresolved.filter((label) => !dismissed.includes(label));
  // The strip below needs two labels to render; a one-speaker transcript has
  // no chip to tap, so the banner would point at nothing.
  if (readOnly || labels.length < 2 || fresh.length === 0) return null;

  return (
    <div className="flex items-start gap-3 rounded-[var(--radius-card)] border border-[var(--color-line-visible)] bg-[var(--color-accent-soft)] px-3.5 py-3 mb-3">
      <Users size={16} strokeWidth={1.8} aria-hidden className="mt-0.5 shrink-0 text-[var(--color-accent-text)]" />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium">Who was on this call?</p>
        <p className="mt-0.5 text-[12px] leading-snug text-[var(--color-text-muted)]">
          Tap a speaker below to name them. Eardrop remembers the voice for next time.
        </p>
      </div>
      <button
        type="button"
        aria-label="Dismiss speaker check"
        title="Dismiss"
        onClick={() => {
          const next = [...new Set([...dismissed, ...unresolved])];
          writeDismissed(key, next);
          setDismissed(next);
        }}
        className="shrink-0 rounded-[var(--radius)] p-1 text-[var(--color-text-muted)] hover:bg-[var(--color-pill-hover)] hover:text-[var(--color-text)] transition-colors"
      >
        <X size={14} strokeWidth={1.8} />
      </button>
    </div>
  );
}
