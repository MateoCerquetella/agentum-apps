import { ipc } from "./ipc";
import { computeSetupStatus } from "./setupStatus";
import { useDownloadStore, useRecordingStore } from "./store";

// The Record button's pre-flight, shared by the Note toolbar and Home. A
// failed click is an error toast, never a silent no-op: it either names the
// permission or the transcription path that is missing, or the backend's own
// refusal (a capture already running, a stale sidecar, and so on).
export async function startRecording(noteId: string): Promise<boolean> {
  try {
    const setup = await computeSetupStatus();
    if (!setup.pipelineReady) {
      const downloading = useDownloadStore.getState().active;
      const message = !setup.micGranted
        ? "Can't record — microphone permission isn't granted yet. Grant it in Settings."
        : setup.stt.kind === "local"
          ? downloading?.modelId === setup.stt.model
            ? `Can't record yet — the transcription model (${setup.stt.model}) is still downloading. Try again when it finishes.`
            : `Can't record — the selected transcription model (${setup.stt.model}) isn't downloaded. Download it in Settings → Transcription.`
          : `Can't record — no API key stored for ${setup.stt.provider}. Add one in Settings → Transcription.`;
      // Mentioning Settings is what makes the Toaster attach its Open
      // Settings shortcut; keep that word in the copy.
      useRecordingStore.getState().pushError({ noteId, message, sticky: true });
      return false;
    }
  } catch {
    // If the predicate can't be computed, fall through and attempt the
    // recording — the backend still surfaces real failures as errors.
  }
  try {
    await ipc.recordingStart(noteId);
    return true;
  } catch (e) {
    useRecordingStore.getState().pushError({ noteId, message: String(e) });
    return false;
  }
}
