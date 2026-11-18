export type Release = {
  version: string;
  date: string;
  title: string;
  summary: string;
  visual?: "filters" | "privacy" | "activity" | "updates" | "speakers" | "webhook" | "export" | "two-factor" | "date" | "audio" | "copilot" | "custom" | "share";
  paragraphs: string[];
  highlights: string[];
  issues: { title: string; reference: string; status: "Open" | "Closed"; url: string }[];
};

export const releases: Release[] = [
  {
    version: "0.1.0",
    date: "2026-11-16",
    title: "Eardrop for Linux and Mac",
    summary: "Meeting notes that hear the call, name the people in it and stay on your computer.",
    visual: "speakers",
    paragraphs: [
      "Eardrop notices when a call takes your microphone and offers to record it, or records it on its own if you turn that on. While the call runs, a see-through box shows what is being said, with the names of people it has heard before, and pins the action items and decisions as they come up.",
      "After you stop, it works out who said what, and remembers voices you have named so the next call names them for you. Summaries and chat over your notes run on your own model through Ollama, and chat finds what you meant, not just the words you typed.",
      "Recordings take a third of the space they used to: the microphone and call audio are kept losslessly, so finding speakers again gives the same answer, and only the mix you listen to is compressed. There are four looks to choose from: Wrayth, Warm, Graphite and a new macOS theme in light and dark.",
    ],
    highlights: [
      "Detects calls and records them, on Linux and Mac.",
      "A live transcript box with names, action items and decisions.",
      "Remembers voices and names speakers for you.",
      "Local summaries and chat; recordings a third of the size.",
    ],
    issues: [],
  },
];

export const latestReleases = [...releases]
  .sort((a, b) => b.date.localeCompare(a.date) || b.version.localeCompare(a.version, undefined, { numeric: true }))
  .slice(0, 3);
