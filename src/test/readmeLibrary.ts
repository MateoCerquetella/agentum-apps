// The English library the README's screenshots are rendered from (mockBoot's
// `readme-*` scenarios). Kept apart from noteLibrary.ts, which the grid's
// layout checks are tuned against.
import type { Client, Folder, Note } from "../lib/ipc";
import { makeNote } from "./fixtures";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

export const README_FOLDERS: Folder[] = [
  { id: "rf1", name: "Clients", created_at: 0, updated_at: 0 },
  { id: "rf2", name: "Product", created_at: 0, updated_at: 0 },
  { id: "rf3", name: "Hiring", created_at: 0, updated_at: 0 },
];

export const README_CLIENTS: Client[] = [
  { id: "rc1", name: "Northwind", created_at: 0, updated_at: 0 },
  { id: "rc2", name: "Bluebird Labs", created_at: 0, updated_at: 0 },
];

function turns(pairs: [string, string][], repeat = 3): string {
  const out: string[] = [];
  for (let r = 0; r < repeat; r++) {
    for (const [who, what] of pairs) out.push(`${who}: ${what}`);
  }
  return out.join("\n");
}

export const README_NOTE_ID = "r1";

export function readmeNotes(now = Date.now()): Note[] {
  return [
    makeNote({
      id: README_NOTE_ID,
      title: "Northwind kickoff: data migration",
      folder_id: "rf1",
      client_id: "rc1",
      created_at: now - 2 * HOUR,
      updated_at: now - 2 * HOUR,
      summary:
        "Northwind wants the whole archive moved before the new year, but has nobody free to check the data as it lands.\n\n" +
        "### Decisions\n\n" +
        "- The migration runs in three batches, the first on 15 September\n" +
        "- We check the data for the first four weeks, then Northwind takes over\n" +
        "- The price holds while the volume stays under 40,000 documents\n\n" +
        "### Action items\n\n" +
        "- **Sara** sends the current field mapping by Friday\n" +
        "- **Daniel** drafts the acceptance checklist for batch one\n" +
        "- **You** book the batch-one review for the 22nd",
      transcript: turns([
        ["You", "So the main question is whether you can check the data yourselves as it comes in."],
        ["Sara Lind", "We have two people who can help, but not full time. That's where I think it breaks."],
        ["Daniel Okafor", "We can take the first four weeks, and you take over once the pattern is clear."],
        ["Sara Lind", "Then we need a clear definition of what counts as accepted."],
        ["You", "Let's write that down this week. Sara, can you send the field mapping by Friday?"],
      ]),
      body: "<p>Kickoff with Northwind</p><p>Ask about the field mapping</p>",
      expected_speakers: 3,
      summary_provider: "ollama",
    }),
    makeNote({
      id: "r2",
      title: "Weekly product sync",
      folder_id: "rf2",
      created_at: now - 1 * DAY,
      updated_at: now - 1 * DAY,
      summary:
        "Release 0.4 ships Thursday. The live transcript box is in, smaller recordings land behind a check, and the Mac build waits a week.\n\n" +
        "- Ship 0.4 on Thursday\n- Move the Mac build to next sprint\n- **Priya** writes the release notes",
      transcript: turns([
        ["Priya Shah", "Release notes are half done; I need the final list of changes."],
        ["You", "The live box and voice memory are in. Recordings got smaller too."],
      ]),
    }),
    makeNote({
      id: "r3",
      title: "1:1 with Priya",
      created_at: now - 2 * DAY,
      updated_at: now - 2 * DAY,
      summary: "Priya wants to own the onboarding redesign next quarter and asked for a mentor on the research side.",
      transcript: turns([["Priya Shah", "I'd like to take the onboarding redesign next quarter."]], 1),
    }),
    makeNote({
      id: "r4",
      title: "Bluebird Labs demo and objections",
      folder_id: "rf1",
      client_id: "rc2",
      created_at: now - 3 * DAY,
      updated_at: now - 3 * DAY,
      summary:
        "Bluebird liked the live transcript but worries about where audio is kept. Everything stays on their own machines, which answered it.\n\n" +
        "- Send the security one-pager\n- Trial for five seats starts Monday",
      transcript: turns([["Tom Becker", "Where does the audio go once the call ends?"]], 1),
    }),
    makeNote({
      id: "r5",
      title: "Interview: senior iOS engineer",
      folder_id: "rf3",
      created_at: now - 4 * DAY,
      updated_at: now - 4 * DAY,
      transcript: turns([["Alex Morgan", "Most of my last two years were on audio capture and offline sync."]], 1),
    }),
    makeNote({
      id: "r6",
      title: "Ideas for the pricing page",
      created_at: now - 6 * DAY,
      updated_at: now - 6 * DAY,
      body: "<p>Lead with privacy: nothing leaves the computer.</p><p>Show the live box in the hero.</p>",
    }),
  ];
}
