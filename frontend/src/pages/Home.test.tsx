import { beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { Home } from "./Home";
import { useNotesStore, useRecordingStore } from "../lib/store";
import type { Note } from "../lib/ipc";

function note(overrides: Partial<Note> = {}): Note {
  const created = overrides.created_at ?? Date.now();
  return {
    id: "note-1",
    title: "Weekly sync",
    body: "",
    transcript: "You: hello",
    summary: "## Action Items\n- Ana sends the deck",
    audio_path: null,
    summary_preset: "meeting",
    folder_id: null,
    language: "",
    summary_provider: "",
    expected_speakers: null,
    detected_language: null,
    created_at: created,
    updated_at: created,
    owner: "",
    workspace_id: "",
    private: false,
    shared_with: [],
    ...overrides,
  };
}

beforeEach(() => {
  localStorage.clear();
  useNotesStore.setState({ notes: [], loaded: true, recordedNoteIds: new Set() });
  useRecordingStore.setState({ status: { noteId: null, phase: "idle" } });
});

describe("Home dashboard", () => {
  it("opens on the latest meeting with its action items", () => {
    useNotesStore.setState({
      notes: [note()],
      loaded: true,
      recordedNoteIds: new Set(["note-1"]),
    });
    render(
      <MemoryRouter>
        <Home />
      </MemoryRouter>,
    );
    expect(screen.getByText("Catch me up")).toBeTruthy();
    expect(screen.getAllByRole("link", { name: "Weekly sync" }).length).toBeGreaterThan(0);
    expect(screen.getAllByText("Ana sends the deck").length).toBeGreaterThan(0);
    expect(screen.getByText("This week")).toBeTruthy();
    expect(screen.getByText("1 note, 1 summarized")).toBeTruthy();
  });

  it("offers the running capture instead of starting a second one", () => {
    useRecordingStore.setState({ status: { noteId: "live-1", phase: "recording" } });
    render(
      <MemoryRouter>
        <Home />
      </MemoryRouter>,
    );
    expect(screen.getByRole("button", { name: "Open live note" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Record" })).toBeNull();
  });

  it("says so when today has no meetings", () => {
    useNotesStore.setState({
      notes: [],
      loaded: true,
      recordedNoteIds: new Set(),
    });
    render(
      <MemoryRouter>
        <Home />
      </MemoryRouter>,
    );
    expect(screen.getByText("No meetings today. Eardrop records automatically when a call starts.")).toBeTruthy();
  });
});
