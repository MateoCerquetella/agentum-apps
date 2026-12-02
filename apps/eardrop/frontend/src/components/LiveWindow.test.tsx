import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import { mockWindows } from "@tauri-apps/api/mocks";
import { mockTauri } from "../test/tauri";
import { LiveWindow, toTurns, type LiveBoot } from "./LiveWindow";

const card: LiveBoot = {
  view: "card",
  noteId: "note-1",
  phase: "recording",
  clock: { activeSince: null, activeAccumMs: 0 },
};

describe("toTurns", () => {
  const line = (key: string, source: "mic" | "sys", text: string, name?: string) => ({ key, source, text, name });

  it("joins one voice's lines into a turn and splits on a new voice or a new name", () => {
    expect(
      toTurns([
        line("m0", "mic", "Hello."),
        line("m1", "mic", "Can you hear me?"),
        line("s0", "sys", "Yes."),
        line("s1", "sys", "Berni here.", "Berni"),
        line("s2", "sys", "On it.", "Berni"),
      ]),
    ).toEqual([
      { source: "mic", text: "Hello. Can you hear me?", name: undefined },
      { source: "sys", text: "Yes.", name: undefined },
      { source: "sys", text: "Berni here. On it.", name: "Berni" },
    ]);
  });

  it("keeps only the latest turns", () => {
    const lines = Array.from({ length: 50 }, (_, i) => line(String(i), i % 2 ? "sys" : "mic", String(i)));
    const turns = toTurns(lines);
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
    const close = vi.fn(() => null);
    mockTauri({ recording_stop: stop, live_window_collapse: collapse, live_window_close: close }, { events: true });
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
    await userEvent.click(screen.getByTitle("Hide into a small tab at the bottom (Esc)"));
    expect(collapse).toHaveBeenCalledTimes(1);
    await userEvent.keyboard("{Escape}");
    expect(collapse).toHaveBeenCalledTimes(2);
    await userEvent.click(screen.getByTitle("Close (show it again from the note or the tray)"));
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("names a line once its voice matches someone, and pins the action items", async () => {
    window.__EARDROP_LIVE__ = card;
    mockTauri({}, { events: true });
    render(<LiveWindow />);

    await act(async () => {
      await emit("live_line", { noteId: "note-1", source: "sys", startMs: 4000, text: "I'll send the deck tomorrow." });
      await emit("live_speaker", { noteId: "note-1", source: "sys", startMs: 4000, name: "Berni" });
      await emit("live_notes", { noteId: "note-1", actions: ["Berni sends the deck tomorrow"], decisions: ["Ship on Friday"] });
    });
    expect(await screen.findByText("Berni")).toBeInTheDocument();
    expect(screen.queryByText("Call")).not.toBeInTheDocument();
    expect(screen.getByText("1 action item · 1 decision ▾")).toBeInTheDocument();
    expect(screen.getByText("Berni sends the deck tomorrow")).toBeInTheDocument();
    await userEvent.click(screen.getByText("1 action item · 1 decision ▾"));
    expect(screen.queryByText("Ship on Friday")).not.toBeInTheDocument();
  });

  it("opens as the tab on the take's time, and brings the box back", async () => {
    window.__EARDROP_LIVE__ = { ...card, view: "pill", phase: "paused", clock: { activeSince: null, activeAccumMs: 65_000 } };
    const expand = vi.fn(() => null);
    mockTauri({ live_window_expand: expand }, { events: true });
    render(<LiveWindow />);

    expect(screen.getByText("1:05")).toBeInTheDocument();
    expect(screen.queryByTitle("Stop recording")).not.toBeInTheDocument();
    await userEvent.click(screen.getByTitle("Show the live transcript (Enter)"));
    expect(expand).toHaveBeenCalledTimes(1);
    (document.activeElement as HTMLElement | null)?.blur();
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
