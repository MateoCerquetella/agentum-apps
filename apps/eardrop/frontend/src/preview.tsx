// Browser preview: the real app with a small in-memory library standing in for
// the Tauri backend. Built as `preview.html` and served by the desktop preview
// launcher; the shipped app never loads this entry.
import { mockTauri } from "./test/tauri";
import type { Note } from "./lib/ipc";

const now = Date.now();
const day = 86_400_000;

let notes: Note[] = [
  {
    id: "n1",
    title: "Quarterly planning",
    body: "<p>The team agreed to ship the new frontend before the next release, with chat ported last.</p><ul><li><p>Owner: Mateo</p></li><li><p>Review on Friday</p></li></ul>",
    transcript: "Hege: Let's start with the roadmap.\nHege: We have three items.\nSpeaker 2: I think the frontend port is first.\nHege: Agreed.",
    summary: "The team agreed to ship the new frontend before the next release, with chat ported last.\n\n## Action Items\n- Mateo ships the new frontend before the next release\n- Review the chat port on Friday\n\n## Decisions\n- Chat is ported last",
    summary_preset: "meeting",
    folder_id: "f1",
    language: "en",
    summary_provider: "",
    created_at: now - day * 2,
    updated_at: now - day * 2,
    owner: "",
    workspace_id: "",
    private: false,
    shared_with: [],
    client_id: null,
    deleted_at: null,
  } as unknown as Note,
  {
    id: "n2",
    title: "Weekly 1:1",
    body: "<p>How did the release go? Smoothly, only one bug report about the updater.</p>",
    transcript: "Michael: How did the release go?\nHege: Smoothly, only one bug report about the updater.",
    summary: "",
    summary_preset: "one_on_one",
    folder_id: "f2",
    language: "en",
    summary_provider: "",
    created_at: now - day * 4,
    updated_at: now - day * 4,
    owner: "",
    workspace_id: "",
    private: false,
    shared_with: [],
    client_id: null,
    deleted_at: null,
  } as unknown as Note,
  {
    id: "n3",
    title: "Untitled",
    body: "<p>Ideas for the Today page: calendar events, email threads, a record button per meeting.</p>",
    transcript: "",
    summary: "",
    summary_preset: "meeting",
    folder_id: null,
    language: "en",
    summary_provider: "",
    created_at: now - day * 9,
    updated_at: now - day * 9,
    owner: "",
    workspace_id: "",
    private: false,
    shared_with: [],
    client_id: null,
    deleted_at: null,
  } as unknown as Note,
];

const folders = [
  { id: "f1", name: "Clients", created_at: now, updated_at: now },
  { id: "f2", name: "1:1s", created_at: now, updated_at: now },
];

mockTauri({
  notes_list: () => notes,
  notes_get: (args) => notes.find((n) => n.id === (args as { id?: string }).id) ?? null,
  notes_create: () => {
    const n = {
      ...notes[0],
      id: `demo-${Date.now()}`,
      title: "",
      body: "",
      transcript: "",
      summary: "",
      folder_id: null,
      created_at: Date.now(),
      updated_at: Date.now(),
    };
    notes = [n, ...notes];
    return n;
  },
  notes_update: (args) => {
    const { id, patch } = args as { id: string; patch: Record<string, unknown> };
    notes = notes.map((n) => (n.id === id ? { ...n, ...patch, updated_at: Date.now() } : n));
    return null;
  },
  notes_delete: (args) => {
    notes = notes.filter((n) => n.id !== (args as { id?: string }).id);
    return null;
  },
  notes_list_trash: () => [],
  folders_list: () => folders,
  folders_create: (args) => {
    const name = (args as { name?: string }).name ?? "Folder";
    return { id: `f-${Date.now()}`, name, created_at: Date.now(), updated_at: Date.now() };
  },
  clients_list: () => [],
  onboarding_completed: () => "true",
  settings_get: (args) => {
    const key = (args as { key?: string }).key;
    if (key === "onboarding_completed") return "true";
    if (key === "language") return "en";
    if (key === "palette") return "warm";
    if (key === "theme") return "light";
    return null;
  },
  settings_set: () => null,
  summary_prompts_list: () => [],
  notes_with_recordings: () => [],
});

// Boot the real app against the mock above.
void import("./main");
