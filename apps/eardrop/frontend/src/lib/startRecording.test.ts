import { beforeEach, describe, expect, it, vi } from "vitest";
import { ipc } from "./ipc";
import { computeSetupStatus, type SetupStatus } from "./setupStatus";
import { useRecordingStore } from "./store";
import { startRecording } from "./startRecording";

vi.mock("./setupStatus", () => ({ computeSetupStatus: vi.fn() }));

const setup = (overrides: Partial<SetupStatus> = {}): SetupStatus => ({
  micGranted: true,
  screenGranted: true,
  stt: { working: true, kind: "local", provider: "local", model: "large-v3-turbo" },
  summaryConfigured: true,
  summaryProvider: "local",
  cloudWorkspace: null,
  language: "en",
  pipelineReady: true,
  ...overrides,
});

beforeEach(() => {
  useRecordingStore.setState({ errors: [] });
  vi.mocked(computeSetupStatus).mockReset();
  vi.restoreAllMocks();
});

describe("startRecording pre-flight", () => {
  it("refuses without a microphone and never starts the backend", async () => {
    const start = vi.spyOn(ipc, "recordingStart").mockResolvedValue(undefined);
    vi.mocked(computeSetupStatus).mockResolvedValue(
      setup({ micGranted: false, pipelineReady: false }),
    );
    expect(await startRecording("note-1")).toBe(false);
    expect(start).not.toHaveBeenCalled();
    const error = useRecordingStore.getState().errors.at(-1);
    expect(error?.message).toContain("microphone permission");
    expect(error?.sticky).toBe(true);
  });

  it("starts the capture once the pipeline is ready", async () => {
    const start = vi.spyOn(ipc, "recordingStart").mockResolvedValue(undefined);
    vi.mocked(computeSetupStatus).mockResolvedValue(setup());
    expect(await startRecording("note-1")).toBe(true);
    expect(start).toHaveBeenCalledWith("note-1");
    expect(useRecordingStore.getState().errors).toHaveLength(0);
  });

  it("reports a backend refusal instead of pretending it started", async () => {
    vi.spyOn(ipc, "recordingStart").mockRejectedValue("already recording");
    vi.mocked(computeSetupStatus).mockResolvedValue(setup());
    expect(await startRecording("note-1")).toBe(false);
    expect(useRecordingStore.getState().errors.at(-1)?.message).toContain("already recording");
  });
});
