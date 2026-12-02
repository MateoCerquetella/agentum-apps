import { beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { ActionItems } from "./ActionItems";
import { useNotesStore } from "../lib/store";
import type { Note } from "../lib/ipc";

function note(overrides: Partial<Note> = {}): Note {
  const created = overrides.created_at ?? 1_700_000_000_000;
  return {
    id: "note-1",
    title: "Weekly sync",
    body: "",
    transcript: "You: hello",
    summary: "",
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
  useNotesStore.setState({ notes: [], loaded: true });
});

describe("ActionItems page", () => {
  it("lists an action from a summary and checks it off", async () => {
    const user = userEvent.setup();
    useNotesStore.setState({
      notes: [note({ summary: "## Action Items\n- Ana sends the deck" })],
      loaded: true,
    });
    render(
      <MemoryRouter>
        <ActionItems />
      </MemoryRouter>,
    );
    expect(screen.getByText("Ana sends the deck")).toBeTruthy();
    const box = screen.getByRole("checkbox", { name: /mark "ana sends the deck" done/i });
    await user.click(box);
    expect(screen.getByText("Nothing open. Nice.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /done 1/i }));
    expect(screen.getByText("Ana sends the deck")).toBeTruthy();
  });

  it("keeps decisions out of the inbox", () => {
    useNotesStore.setState({
      notes: [note({ summary: "## Decisions\n- Move to staging" })],
      loaded: true,
    });
    render(
      <MemoryRouter>
        <ActionItems />
      </MemoryRouter>,
    );
    expect(screen.getByText("No action items yet.")).toBeTruthy();
  });
});
