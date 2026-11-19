import { beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { Home } from "./Home";
import { useNotesStore, useRecordingStore } from "../lib/store";
import { mockTauri } from "../test/tauri";
import type { Dashboard, Note } from "../lib/ipc";

function note(overrides: Partial<Note> = {}): Note {
  const created = overrides.created_at ?? Date.now();
  return {
    id: "note-1",
    title: "Weekly sync",
    body: "",
    transcript: "You: hello\nBerni: hi",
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

function dashboard(overrides: Partial<Dashboard> = {}): Dashboard {
  return {
    generatedAt: Date.now(),
    model: "local-model",
    cached: false,
    stale: false,
    available: true,
    error: null,
    headline: "Shipping the dashboard",
    brief: "You spent the week turning meeting notes into a dashboard.",
    focus: "Pick a calendar provider and wire the feed.",
    themes: [
      { name: "Dashboard", summary: "A local-model brief over the week.", noteIds: ["note-1"] },
    ],
    openLoops: [{ text: "Pick a calendar provider", noteId: "note-1", noteTitle: "Weekly sync" }],
    decisions: [{ text: "Use the local model", noteId: "note-1", noteTitle: "Weekly sync" }],
    people: [{ name: "Berni", turns: 12 }],
    stats: { notes: 1, meetings: 1, hours: 1.5, people: 1, openLoops: 1, decisions: 1 },
    days: Array.from({ length: 7 }, (_, i) => ({
      date: `2026-11-${String(12 + i).padStart(2, "0")}`,
      meetings: i === 6 ? 1 : 0,
    })),
    ...overrides,
  };
}

beforeEach(() => {
  localStorage.clear();
  useNotesStore.setState({ notes: [], loaded: true, recordedNoteIds: new Set() });
  useRecordingStore.setState({ status: { noteId: null, phase: "idle" } });
});

describe("Home dashboard", () => {
  it("renders the local model's brief, themes, loops and people", async () => {
    mockTauri({
      dashboard_cached: () => null,
      dashboard_digest: () => dashboard(),
    });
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
    expect(await screen.findByText("Shipping the dashboard")).toBeTruthy();
    expect(screen.getByText("Dashboard")).toBeTruthy();
    expect(screen.getByText("Pick a calendar provider")).toBeTruthy();
    expect(screen.getByText("Berni")).toBeTruthy();
    expect(screen.getByText("Use the local model")).toBeTruthy();
    expect(screen.getByText("Catch up")).toBeTruthy();
    expect(screen.getAllByText("Weekly sync").length).toBeGreaterThan(0);
  });

  it("says so when today has no meetings", async () => {
    mockTauri({
      dashboard_cached: () => null,
      dashboard_digest: () => dashboard({ themes: [], openLoops: [], decisions: [], people: [] }),
    });
    useNotesStore.setState({ notes: [], loaded: true, recordedNoteIds: new Set() });
    render(
      <MemoryRouter>
        <Home />
      </MemoryRouter>,
    );
    expect(
      await screen.findByText("No meetings today. Eardrop records automatically when a call starts."),
    ).toBeTruthy();
  });

  it("offers the running capture instead of starting a second one", () => {
    mockTauri({ dashboard_cached: () => null, dashboard_digest: () => null });
    useRecordingStore.setState({ status: { noteId: "live-1", phase: "recording" } });
    render(
      <MemoryRouter>
        <Home />
      </MemoryRouter>,
    );
    expect(screen.getByRole("button", { name: "Open live note" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Record" })).toBeNull();
  });
});
