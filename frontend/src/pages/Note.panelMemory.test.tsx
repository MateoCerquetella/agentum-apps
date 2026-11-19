import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { cleanup, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderApp } from "../test/app";
import { makeNote } from "../test/fixtures";
import { mockLayoutBox } from "../test/layout";

// The context panel opens on every note the way the user last left it.

beforeAll(() => mockLayoutBox());
beforeEach(() => localStorage.clear());

function openNote(id: string) {
  const note = makeNote({ id, title: `Note ${id}` });
  renderApp(`/note/${id}`, {
    notes_list: () => [note],
    notes_get: () => note,
    note_timeline: () => [],
  });
}

const toggle = () => screen.findByRole("button", { name: "Toggle context panel" });

describe("the note's context panel", () => {
  it("opens by default", async () => {
    openNote("n1");
    expect(await toggle()).toHaveAttribute("aria-pressed", "true");
  });

  it("stays closed on the next note once the user closed it", async () => {
    openNote("n1");
    await userEvent.click(await toggle());
    expect(await toggle()).toHaveAttribute("aria-pressed", "false");
    cleanup();

    openNote("n2");
    expect(await toggle()).toHaveAttribute("aria-pressed", "false");
  });

  it("reopens on the next note once the user opened it again", async () => {
    localStorage.setItem("eardrop.panelOpen", "false");
    openNote("n1");
    await userEvent.click(await toggle());
    cleanup();

    openNote("n2");
    expect(await toggle()).toHaveAttribute("aria-pressed", "true");
  });

  it("opens at the width the user last dragged it to", async () => {
    localStorage.setItem("eardrop.panelWidth", "520");
    openNote("n1");
    await toggle();
    const panel = document.querySelector<HTMLElement>("[aria-hidden='false'][style*='width']");
    expect(panel?.style.width).toBe("520px");
  });
});

describe("a note with a recording", () => {
  it("opens the panel even after the user closed it on a previous note", async () => {
    localStorage.setItem("eardrop.panelOpen", "false");
    const note = makeNote({
      id: "n1",
      title: "Recorded note",
      transcript: "You: hello\nBerni: hi",
      summary: "They said hello.",
    });
    renderApp(`/note/n1`, {
      notes_list: () => [note],
      notes_get: () => note,
      note_timeline: () => [],
    });
    expect(await toggle()).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Transcript" })).toBeTruthy();
  });
});

describe("the context panel's window cap", () => {
  it("gives way to the body column on a narrow window, keeping the saved width", async () => {
    // 900px of columns leaves the panel 900 - BODY_MIN (420) = 480px.
    const clientWidth = Object.getOwnPropertyDescriptor(Element.prototype, "clientWidth");
    Object.defineProperty(Element.prototype, "clientWidth", { configurable: true, get: () => 900 });
    try {
      localStorage.setItem("eardrop.panelWidth", "600");
      openNote("n1");
      await toggle();
      const panel = document.querySelector<HTMLElement>("[aria-hidden='false'][style*='width']");
      expect(panel?.style.width).toBe("480px");
      expect(localStorage.getItem("eardrop.panelWidth")).toBe("600");
    } finally {
      if (clientWidth) Object.defineProperty(Element.prototype, "clientWidth", clientWidth);
    }
  });
});
