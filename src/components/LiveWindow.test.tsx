import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import { mockWindows } from "@tauri-apps/api/mocks";
import { mockTauri } from "../test/tauri";
import { addLine, LiveWindow, type LiveBoot } from "./LiveWindow";

const card: LiveBoot = {
  view: "card",
  noteId: "note-1",
  phase: "recording",
  clock: { activeSince: null, activeAccumMs: 0 },
};

describe("addLine", () => {
  it("joins lines from one side into a turn and starts a new one when the side changes", () => {
    let turns = addLine([], { source: "mic", text: "Hello." });
    turns = addLine(turns, { source: "mic", text: "Can you hear me?" });
    turns = addLine(turns, { source: "sys", text: "Yes." });
    expect(turns).toEqual([
      { source: "mic", text: "Hello. Can you hear me?" },
      { source: "sys", text: "Yes." },
    ]);
  });

  it("keeps only the latest turns", () => {
    let turns = addLine([], { source: "mic", text: "0" });
    for (let i = 1; i < 50; i++) turns = addLine(turns, { source: i % 2 ? "sys" : "mic", text: String(i) });
    expect(turns).toHaveLength(40);
    expect(turns[39].text).toBe("49");
  });
});

describe("LiveWindow", () => {
  afterEach(() => {
    delete window.__EARDROP_LIVE__;
  });

  it("names each line by its side of the call, and stops and hides", async () => {
    window.__EARDROP_LIVE__ = card;
    const stop = vi.fn(() => null);
    const collapse = vi.fn(() => null);
    mockTauri({ recording_stop: stop, live_window_collapse: collapse }, { events: true });
    render(<LiveWindow />);

    await act(async () => {
      await emit("live_line", { noteId: "other", source: "mic", startMs: 0, text: "Not this meeting." });
      await emit("live_line", { noteId: "note-1", source: "mic", startMs: 0, text: "Hello everyone." });
      await emit("live_line", { noteId: "note-1", source: "sys", startMs: 2000, text: "Hi, the budget lands in March." });
    });
    expect(await screen.findByText("Hello everyone.")).toBeInTheDocument();
    expect(screen.getByText("You")).toBeInTheDocument();
    expect(screen.getByText("Hi, the budget lands in March.")).toBeInTheDocument();
    expect(screen.getByText("Call")).toBeInTheDocument();
    expect(screen.queryByText("Not this meeting.")).not.toBeInTheDocument();

    await userEvent.click(screen.getByTitle("Stop recording"));
    expect(stop).toHaveBeenCalled();
    await userEvent.click(screen.getByTitle("Hide into a small bar at the bottom (Esc)"));
    expect(collapse).toHaveBeenCalledTimes(1);
    await userEvent.keyboard("{Escape}");
    expect(collapse).toHaveBeenCalledTimes(2);
  });

  it("opens as a pill on the take's phase and time, and brings the card back", async () => {
    window.__EARDROP_LIVE__ = { ...card, view: "pill", phase: "paused", clock: { activeSince: null, activeAccumMs: 65_000 } };
    const expand = vi.fn(() => null);
    mockTauri({ live_window_expand: expand }, { events: true });
    render(<LiveWindow />);

    expect(screen.getByText("Paused")).toBeInTheDocument();
    expect(screen.getByText("1:05")).toBeInTheDocument();
    await act(async () => {
      await emit("live_line", { noteId: "note-1", source: "sys", startMs: 0, text: "Let's pick it up after lunch." });
    });
    expect(await screen.findByText("Let's pick it up after lunch.")).toBeInTheDocument();
    expect(screen.getByText("Call")).toBeInTheDocument();
    await userEvent.click(screen.getByTitle("Show the live transcript (Enter)"));
    expect(expand).toHaveBeenCalledTimes(1);
    await userEvent.keyboard("{Enter}");
    expect(expand).toHaveBeenCalledTimes(2);
  });

  it("drags from anywhere but its buttons, and resizes from the corner", async () => {
    window.__EARDROP_LIVE__ = card;
    const drag = vi.fn(() => null);
    const resize = vi.fn(() => null);
    mockTauri({ "plugin:window|start_dragging": drag, "plugin:window|start_resize_dragging": resize }, { events: true });
    mockWindows("live");
    render(<LiveWindow />);

    fireEvent.mouseDown(screen.getByText("Recording"));
    await waitFor(() => expect(drag).toHaveBeenCalledTimes(1));
    fireEvent.mouseDown(screen.getByTitle("Open the note"));
    fireEvent.mouseDown(screen.getByTitle("Drag to resize"));
    await waitFor(() => expect(resize).toHaveBeenCalledWith(expect.objectContaining({ value: "SouthEast" })));
    expect(drag).toHaveBeenCalledTimes(1);
  });
});
