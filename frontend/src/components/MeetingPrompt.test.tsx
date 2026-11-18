import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { mockTauri } from "../test/tauri";
import { MeetingPrompt } from "./MeetingPrompt";

describe("MeetingPrompt", () => {
  afterEach(() => {
    delete window.__EARDROP_MEETING__;
  });

  it("offers to record the call that took the microphone, or not now", async () => {
    window.__EARDROP_MEETING__ = { ask: "start", app: "Chromium input" };
    const answer = vi.fn(() => null);
    const dismiss = vi.fn(() => null);
    mockTauri({ meeting_prompt_answer: answer, meeting_prompt_dismiss: dismiss });
    render(<MeetingPrompt />);

    expect(screen.getByText("Meeting detected")).toBeInTheDocument();
    expect(screen.getByText("Chromium input is using the microphone.")).toBeInTheDocument();
    await userEvent.click(screen.getByText("Start recording"));
    expect(answer).toHaveBeenCalledWith(expect.objectContaining({ ask: "start" }));
    await userEvent.click(screen.getByText("Not now"));
    expect(dismiss).toHaveBeenCalled();
  });

  it("offers to stop once the call let go", () => {
    window.__EARDROP_MEETING__ = { ask: "stop", app: "Zoom" };
    mockTauri({});
    render(<MeetingPrompt />);
    expect(screen.getByText("Meeting ended")).toBeInTheDocument();
    expect(screen.getByText("Stop recording")).toBeInTheDocument();
  });
});
