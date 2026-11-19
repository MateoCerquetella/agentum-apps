import { beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SpeakerCheck } from "./SpeakerCheck";

const KEY = "eardrop.speakerCheck.note-1";

beforeEach(() => {
  localStorage.clear();
});

describe("SpeakerCheck", () => {
  it("asks for a name when the transcript still has numbered speakers", () => {
    render(<SpeakerCheck noteId="note-1" transcript={"Speaker 1: hi\nYou: hello"} />);
    expect(screen.getByText("Who was on this call?")).toBeTruthy();
  });

  it("stays out of the way when every speaker already has a name", () => {
    const { container } = render(
      <SpeakerCheck noteId="note-1" transcript={"Berni: hi\nYou: hello"} />,
    );
    expect(container).toBeEmptyDOMElement();
  });

  it("remembers a dismissal per note", async () => {
    const user = userEvent.setup();
    render(<SpeakerCheck noteId="note-1" transcript={"Speaker 1: hi\nYou: hello"} />);
    await user.click(screen.getByRole("button", { name: /dismiss speaker check/i }));
    expect(screen.queryByText("Who was on this call?")).toBeNull();
    expect(JSON.parse(localStorage.getItem(KEY) ?? "[]")).toEqual(["Speaker 1"]);
  });

  it("comes back only for a speaker the user has not dismissed", () => {
    localStorage.setItem(KEY, JSON.stringify(["Speaker 1"]));
    const { rerender } = render(
      <SpeakerCheck noteId="note-1" transcript={"Speaker 1: hi\nSpeaker 2: hey\nYou: hello"} />,
    );
    expect(screen.getByText("Who was on this call?")).toBeTruthy();
    rerender(<SpeakerCheck noteId="note-1" transcript={"Berni: hi\nSpeaker 2: hey\nYou: hello"} />);
    expect(screen.getByText("Who was on this call?")).toBeTruthy();
  });

  it("does not prompt when there is only one label and no strip to tap", () => {
    const { container } = render(
      <SpeakerCheck noteId="note-1" transcript={"Speaker 1: solo monologue"} />,
    );
    expect(container).toBeEmptyDOMElement();
  });

  it("does not prompt while the note is read-only", () => {
    const { container } = render(
      <SpeakerCheck noteId="note-1" transcript={"Speaker 1: hi\nYou: hello"} readOnly />,
    );
    expect(container).toBeEmptyDOMElement();
  });
});
