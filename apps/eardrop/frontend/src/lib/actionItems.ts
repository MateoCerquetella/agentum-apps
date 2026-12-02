import { useEffect, useState } from "react";
import type { Note } from "./ipc";
import { extractSpeakerLabels } from "./speakers";

// Action items and decisions for the zero-notes workflow. Two sources feed
// them: the live call card (persisted here from its `live_notes` events) and
// the "Action Items" / "Decisions" sections a summary happens to carry. The
// inbox is derived, not stored in SQLite: a summary regenerated with better
// wording simply yields a new item, and the checked state is keyed by note +
// text so rewording is the only thing that resets it.

export type ActionKind = "action" | "decision";
export type ActionSource = "live" | "summary";

export type ActionItem = {
  id: string;
  noteId: string;
  noteTitle: string;
  noteCreatedAt: number;
  text: string;
  kind: ActionKind;
  source: ActionSource;
  owner: string | null;
  done: boolean;
};

export type LiveNotes = { actions: string[]; decisions: string[] };

export const LIVE_NOTES_EVENT = "eardrop:live-notes";
export const ACTION_DONE_EVENT = "eardrop:action-done";

const LIVE_PREFIX = "eardrop.liveNotes.";
const DONE_KEY = "eardrop.actionItems.done.v1";

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function readJson<T>(key: string, fallback: T): T {
  const raw = storage()?.getItem(key);
  if (!raw) return fallback;
  try {
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function writeJson(key: string, value: unknown): void {
  try {
    storage()?.setItem(key, JSON.stringify(value));
  } catch {
    // A full or disabled store must not take the page down; the next live
    // update or reload simply starts from what is still there.
  }
}

function notify(name: string): void {
  if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent(name));
}

/** Bumps whenever a live look or a checkbox changes the derived list. */
export function useActionItemsVersion(): number {
  const [version, setVersion] = useState(0);
  useEffect(() => {
    const bump = () => setVersion((v) => v + 1);
    window.addEventListener(LIVE_NOTES_EVENT, bump);
    window.addEventListener(ACTION_DONE_EVENT, bump);
    return () => {
      window.removeEventListener(LIVE_NOTES_EVENT, bump);
      window.removeEventListener(ACTION_DONE_EVENT, bump);
    };
  }, []);
  return version;
}

export function readLiveNotes(noteId: string): LiveNotes | null {
  const value = readJson<LiveNotes | null>(`${LIVE_PREFIX}${noteId}`, null);
  if (!value || !Array.isArray(value.actions) || !Array.isArray(value.decisions)) return null;
  return {
    actions: value.actions.filter((s): s is string => typeof s === "string"),
    decisions: value.decisions.filter((s): s is string => typeof s === "string"),
  };
}

/** Called from the `live_notes` listener; the last look before stop wins. */
export function saveLiveNotes(noteId: string, actions: string[], decisions: string[]): void {
  const next = {
    actions: uniqueClean(actions),
    decisions: uniqueClean(decisions),
  };
  if (next.actions.length === 0 && next.decisions.length === 0) return;
  writeJson(`${LIVE_PREFIX}${noteId}`, next);
  notify(LIVE_NOTES_EVENT);
}

type DoneMap = Record<string, true>;

function readDone(): DoneMap {
  const value = readJson<DoneMap>(DONE_KEY, {});
  return value && typeof value === "object" ? value : {};
}

export function isActionDone(id: string): boolean {
  return readDone()[id] === true;
}

export function setActionDone(id: string, done: boolean): void {
  const map = readDone();
  if (done) map[id] = true;
  else delete map[id];
  writeJson(DONE_KEY, map);
  notify(ACTION_DONE_EVENT);
}

/** Stable across renders and across a live/summary duplicate of one item. */
export function actionItemId(noteId: string, kind: ActionKind, text: string): string {
  return JSON.stringify([noteId, kind, normalize(text)]);
}

type Parsed = { text: string; owner: string | null; kind: ActionKind; source: ActionSource };

const BULLET = /^(?:[-*•]|\d+[.)])\s+(.*)$/;
const CHECKBOX = /^\[[ xX]\]\s+(.*)$/;
const EXPLICIT = /^(?:\*\*)?(action items?|action|next steps?|todo|to-do|follow[- ]?up|decision)\s*(?::|–|—|-)\s*(?:\*\*)?\s*(.+)$/i;
const ACTION_HEADING = /\b(action items?|actions?|next steps?|follow[- ]?ups?|to[- ]?dos?|tasks?)\b/i;
const DECISION_HEADING = /\bdecisions?\b/i;
const NOT_A_NAME = /^(action|actions|action items?|decision|decisions|next step|next steps|todo|to-do|follow[- ]?up|the goal|current setup|required permissions|how it works)$/i;

function normalize(text: string): string {
  return text.toLowerCase().replace(/\s+/g, " ").replace(/[.;:,!?]+$/g, "").trim();
}

function cleanItem(text: string): string {
  return text
    .replace(/\*\*|__|`/g, "")
    .replace(/^[-*•]\s+/, "")
    .replace(/\s+/g, " ")
    .trim();
}

function uniqueClean(items: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of items) {
    const text = cleanItem(raw).replace(/[;,]+$/, "");
    if (text.length < 2) continue;
    const key = normalize(text);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(text);
  }
  return out;
}

/**
 * A heading we recognise, `null` for a heading that ends the current section,
 * or `undefined` for ordinary prose that leaves the section alone.
 */
function headingKind(line: string): ActionKind | null | undefined {
  const trimmed = line.trim();
  // A task line that happens to end in a colon ("- Owner:") is not a heading.
  if (/^(?:[-*•]|\d+[.)])\s+/.test(trimmed)) return undefined;
  const isHash = trimmed.startsWith("#");
  const isBold = /^\*\*[^*].*\*\*$/.test(trimmed) || /^__[^_].*__$/.test(trimmed);
  const isColon = trimmed.length <= 90 && trimmed.endsWith(":");
  if (!isHash && !isBold && !isColon) return undefined;
  const text = trimmed
    .replace(/^#+\s*/, "")
    .replace(/\*\*|__/g, "")
    .replace(/:\s*$/, "")
    .trim();
  if (DECISION_HEADING.test(text)) return "decision";
  if (ACTION_HEADING.test(text)) return "action";
  return null;
}

function parseOwner(text: string, knownNames: string[]): { text: string; owner: string | null } {
  const body = text.trim();
  const at = body.match(/^@([\p{L}\p{N}][\p{L}\p{N} .'_-]{0,39})\s*(?::|–|—|-)\s+(.+)$/u);
  if (at) return { owner: at[1].trim(), text: cleanItem(at[2]) };

  // A speaker the transcript already names is the safest plain `Name:` form.
  const bold = body.match(/^\*\*([^*]{1,40})\*\*\s*:?\s*(.+)$/);
  if (bold) {
    const name = bold[1].trim().replace(/:$/, "").trim();
    if (name && !NOT_A_NAME.test(name)) return { owner: name, text: cleanItem(bold[2]) };
  }
  const plain = body.match(/^([\p{L}][\p{L}\p{N} .'_-]{1,30})\s*:\s+(.+)$/u);
  if (plain) {
    const name = plain[1].trim();
    const known = knownNames.some((n) => n.toLowerCase() === name.toLowerCase());
    if (known || name.toLowerCase() === "you") {
      return { owner: name, text: cleanItem(plain[2]) };
    }
  }
  return { owner: null, text: cleanItem(body) };
}

/**
 * The action or decision bullets a summary carries. Only headings and list
 * bullets count; a plain paragraph under "Action Items" is prose, not a task.
 */
export function parseSummaryItems(summary: string, kind: ActionKind, knownNames: string[] = []): Parsed[] {
  const out: Parsed[] = [];
  let section: ActionKind | null = null;
  for (const raw of summary.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    const heading = headingKind(line);
    if (heading !== undefined) {
      section = heading;
      continue;
    }
    const bullet = line.match(BULLET);
    let body = bullet ? bullet[1].trim() : line;
    const checkbox = body.match(CHECKBOX);
    if (checkbox) body = checkbox[1].trim();

    const explicit = body.match(EXPLICIT);
    // A short label bullet ("- Owner:") introduces the list; it is not a task.
    if (!explicit && body.endsWith(":") && body.split(/\s+/).length <= 3) continue;
    // A loose `**Action:** …` line is still a task; a loose paragraph is not.
    if (!bullet && !explicit) continue;
    let itemKind: ActionKind | null = null;
    if (explicit) {
      itemKind = explicit[1].toLowerCase().startsWith("decision") ? "decision" : "action";
      body = explicit[2];
    } else if (checkbox) {
      itemKind = "action";
    } else if (section) {
      itemKind = section;
    }
    if (itemKind !== kind) continue;

    const parsed = parseOwner(body, knownNames);
    if (parsed.text.length < 3) continue;
    out.push({ ...parsed, kind, source: "summary" });
  }
  return out;
}

function itemsFromLive(noteId: string, knownNames: string[]): Parsed[] {
  const live = readLiveNotes(noteId);
  if (!live) return [];
  const actions = live.actions.map((text) => ({ ...parseOwner(text, knownNames), kind: "action" as const, source: "live" as const }));
  const decisions = live.decisions.map((text) => ({ ...parseOwner(text, knownNames), kind: "decision" as const, source: "live" as const }));
  return [...actions, ...decisions];
}

/** One note's action items and decisions, live items winning over summary ones. */
export function collectFromNote(note: Note): ActionItem[] {
  const known = extractSpeakerLabels(note.transcript);
  const summary = [
    ...parseSummaryItems(note.summary, "action", known),
    ...parseSummaryItems(note.summary, "decision", known),
  ];
  const byKey = new Map<string, Parsed>();
  for (const item of summary) byKey.set(`${item.kind}:${normalize(item.text)}`, item);
  for (const item of itemsFromLive(note.id, known)) {
    const key = `${item.kind}:${normalize(item.text)}`;
    const existing = byKey.get(key);
    if (existing) {
      existing.source = "live";
      existing.owner ??= item.owner;
    } else {
      byKey.set(key, item);
    }
  }
  const title = note.title.trim() || "Untitled";
  return [...byKey.values()].map((item) => {
    const id = actionItemId(note.id, item.kind, item.text);
    return {
      id,
      noteId: note.id,
      noteTitle: title,
      noteCreatedAt: note.created_at,
      text: item.text,
      kind: item.kind,
      source: item.source,
      owner: item.owner,
      done: isActionDone(id),
    };
  });
}

export function collectActionItems(notes: Note[]): ActionItem[] {
  return notes
    .flatMap(collectFromNote)
    .filter((item) => item.kind === "action")
    .sort((a, b) => b.noteCreatedAt - a.noteCreatedAt || a.text.localeCompare(b.text));
}

export function collectDecisions(notes: Note[]): ActionItem[] {
  return notes
    .flatMap(collectFromNote)
    .filter((item) => item.kind === "decision")
    .sort((a, b) => b.noteCreatedAt - a.noteCreatedAt || a.text.localeCompare(b.text));
}

/** Open action items across the library, for the sidebar badge. */
export function openActionCount(notes: Note[]): number {
  return collectActionItems(notes).filter((item) => !item.done).length;
}
