import { beforeEach, describe, expect, it } from "vitest";
import type { Note } from "./ipc";
import {
  actionItemId,
  collectActionItems,
  collectDecisions,
  collectFromNote,
  isActionDone,
  openActionCount,
  parseSummaryItems,
  saveLiveNotes,
  setActionDone,
} from "./actionItems";

function note(overrides: Partial<Note> = {}): Note {
  const created = overrides.created_at ?? 1_700_000_000_000;
  return {
    id: "note-1",
    title: "Weekly sync",
    body: "",
    transcript: "You: hello\nBerni: hi",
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

const MEETING = `
# Meeting notes

## Action Items
- [ ] Ana sends the deck by Friday
- **Berni:** update the MQTT config
Ship the build

## Decisions
- Move testing to staging
`;

beforeEach(() => {
  localStorage.clear();
});

describe("summary action-item parsing", () => {
  it("reads checklist items and bullets under an Action Items heading", () => {
    const items = parseSummaryItems(MEETING, "action", ["Berni"]);
    expect(items.map((i) => i.text)).toEqual([
      "Ana sends the deck by Friday",
      "update the MQTT config",
    ]);
    expect(items[1].owner).toBe("Berni");
  });

  it("reads decisions separately", () => {
    const items = parseSummaryItems(MEETING, "decision");
    expect(items.map((i) => i.text)).toEqual(["Move testing to staging"]);
  });

  it("honours an explicit Action: prefix outside a heading", () => {
    const items = parseSummaryItems(
      "### 1. Technical\n*   **Action:** Unlink OneDrive and free the disk",
      "action",
    );
    expect(items.map((i) => i.text)).toEqual(["Unlink OneDrive and free the disk"]);
  });

  it("does not turn ordinary bullets in an unrelated section into tasks", () => {
    const items = parseSummaryItems(
      "### Game Discussion\n- The team discussed GTA 6 pricing\n- It launches in Brazil",
      "action",
    );
    expect(items).toEqual([]);
  });

  it("does not mistake a bullet ending in a colon for a new heading", () => {
    const items = parseSummaryItems(
      "## Action Items\n- Owner:\n- Ana sends the deck",
      "action",
    );
    expect(items.map((i) => i.text)).toEqual(["Ana sends the deck"]);
  });

  it("only takes a plain Name: owner when the transcript names that person", () => {
    const withKnown = parseSummaryItems("## Action Items\n- Berni: update MQTT", "action", ["Berni"]);
    expect(withKnown[0]).toMatchObject({ owner: "Berni", text: "update MQTT" });
    const unknown = parseSummaryItems("## Action Items\n- Staging: move all testing", "action", ["Berni"]);
    expect(unknown[0].owner).toBeNull();
    expect(unknown[0].text).toBe("Staging: move all testing");
  });
});

describe("collecting items across sources", () => {
  it("merges a live item with its summary duplicate and keeps the live source", () => {
    const n = note({
      summary: "## Action Items\n- Ana sends the deck",
    });
    saveLiveNotes(n.id, ["Ana sends the deck", "Berni books the room"], []);
    const items = collectFromNote(n);
    const actions = items.filter((i) => i.kind === "action");
    expect(actions.map((i) => i.text)).toEqual(["Ana sends the deck", "Berni books the room"]);
    expect(actions[0].source).toBe("live");
    expect(actions[1].source).toBe("live");
  });

  it("stores the checked state under the note and text, not the source", () => {
    const n = note({ summary: "## Action Items\n- Ana sends the deck" });
    const [item] = collectActionItems([n]);
    expect(isActionDone(item.id)).toBe(false);
    setActionDone(item.id, true);
    expect(isActionDone(item.id)).toBe(true);
    expect(isActionDone(actionItemId(n.id, "action", "ana sends the deck."))).toBe(true);
    expect(collectActionItems([n])[0].done).toBe(true);
    setActionDone(item.id, false);
    expect(collectActionItems([n])[0].done).toBe(false);
  });

  it("sorts by note date and counts only open actions", () => {
    const older = note({
      id: "old",
      title: "Older",
      created_at: 1_000,
      summary: "## Action Items\n- old task",
    });
    const newer = note({
      id: "new",
      title: "Newer",
      created_at: 2_000,
      summary: "## Action Items\n- new task",
    });
    const items = collectActionItems([older, newer]);
    expect(items.map((i) => i.text)).toEqual(["new task", "old task"]);
    expect(openActionCount([older, newer])).toBe(2);
    setActionDone(items[0].id, true);
    expect(openActionCount([older, newer])).toBe(1);
  });

  it("keeps decisions out of the action inbox", () => {
    const n = note({ summary: MEETING });
    expect(collectActionItems([n])).toHaveLength(2);
    expect(collectDecisions([n]).map((i) => i.text)).toEqual(["Move testing to staging"]);
  });
});
