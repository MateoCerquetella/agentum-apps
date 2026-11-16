import { useEffect, useState } from "react";
import { Row } from "./Section";
import { ipc, type KnownVoice } from "../../../lib/ipc";

/**
 * The voice memory (src-tauri/src/voices.rs): the people Eardrop recognises by
 * voice, each learned from a note where the user renamed a speaker to them.
 * Forget drops a voice; it stays out until the user names that person again.
 */
export function KnownVoices() {
  const [voices, setVoices] = useState<KnownVoice[] | null>(null);

  useEffect(() => {
    let live = true;
    ipc.voicesList().then(
      (v) => live && setVoices(v),
      () => live && setVoices([]),
    );
    return () => {
      live = false;
    };
  }, []);

  async function forget(name: string) {
    await ipc.voicesForget(name);
    setVoices((v) => (v ?? []).filter((voice) => voice.name !== name));
  }

  return (
    <Row
      label="Voices Eardrop knows"
      description="Rename a speaker in a note to a person's name, say Speaker 2 to Ana, and later calls label that voice Ana. Fingerprints of voices stay on this computer."
    >
      {voices === null ? null : voices.length === 0 ? (
        <p className="text-xs text-[var(--color-text-muted)]">None yet.</p>
      ) : (
        <ul className="flex flex-col gap-1">
          {voices.map((voice) => (
            <li key={voice.name} className="flex items-center gap-3 text-sm">
              <span className="font-medium">{voice.name}</span>
              <span className="text-xs text-[var(--color-text-muted)]">
                learned from {Math.max(1, Math.round(voice.seconds / 60))} min of speech
              </span>
              <span className="flex-1" />
              <button
                type="button"
                className="nd-btn"
                title={`Forget ${voice.name}'s voice`}
                onClick={() => void forget(voice.name)}
              >
                Forget
              </button>
            </li>
          ))}
        </ul>
      )}
    </Row>
  );
}
