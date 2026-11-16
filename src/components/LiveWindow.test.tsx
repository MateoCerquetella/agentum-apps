import { afterEach, describe, expect, it, vi } from "vitest";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import { mockTauri } from "../test/tauri";
import { LiveWindow } from "./LiveWindow";

describe("LiveWindow", () => {
  afterEach(() => {
    delete window.__EARDROP_LIVE_NOTE__;
  });

  it("follows the recording's transcript and stops it", async () => {
    window.__EARDROP_LIVE_NOTE__ = "note-1";
    const stop = vi.fn(() => null);
    mockTauri(
      {
        notes_get: () => ({ id: "note-1", transcript: "Hello everyone." }),
        recording_stop: stop,
      },
      { events: true },
    );
    render(<LiveWindow />);

    expect(await screen.findByText("Hello everyone.")).toBeInTheDocument();

    await act(async () => {
      await emit("transcript_replaced", { noteId: "other", text: "Not this meeting." });
      await emit("transcript_replaced", { noteId: "note-1", text: "Hello everyone. The budget lands in March." });
    });
    expect(await screen.findByText("Hello everyone. The budget lands in March.")).toBeInTheDocument();
    expect(screen.queryByText("Not this meeting.")).not.toBeInTheDocument();

    await userEvent.click(screen.getByTitle("Stop recording"));
    expect(stop).toHaveBeenCalled();
  });
});
