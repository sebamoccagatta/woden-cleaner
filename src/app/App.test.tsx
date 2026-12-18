import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "./App";
import { messages } from "../shared/i18n";
import { SECTIONS } from "./sections";

function getNav() {
  return screen.getByRole("navigation", { name: messages.app.navigationLabel });
}

describe("App shell navigation", () => {
  it("starts on the home section with the current page marked", () => {
    render(<App />);
    expect(
      within(getNav()).getByRole("button", { name: messages.sections.home.label }),
    ).toHaveAttribute("aria-current", "page");
    expect(
      screen.getByRole("heading", { level: 1, name: messages.sections.home.label }),
    ).toBeInTheDocument();
  });

  it("moves between sections and marks only the active one", () => {
    render(<App />);
    const nav = getNav();
    fireEvent.click(within(nav).getByRole("button", { name: messages.sections.storage.label }));

    expect(
      screen.getByRole("heading", { level: 1, name: messages.sections.storage.label }),
    ).toBeInTheDocument();
    expect(
      within(nav).getByRole("button", { name: messages.sections.storage.label }),
    ).toHaveAttribute("aria-current", "page");
    expect(
      within(nav).getByRole("button", { name: messages.sections.home.label }),
    ).not.toHaveAttribute("aria-current");
  });

  it("gives every secondary section its own empty state and capabilities", () => {
    render(<App />);
    const nav = getNav();
    const secondary = SECTIONS.filter((section) => section.id !== "home");

    for (const section of secondary) {
      const copy = messages.sections[section.id as Exclude<typeof section.id, "home">];
      fireEvent.click(within(nav).getByRole("button", { name: copy.label }));

      expect(screen.getByRole("heading", { level: 1, name: copy.label })).toBeInTheDocument();
      expect(screen.getByText(copy.emptyTitle)).toBeInTheDocument();
      for (const capability of copy.capabilities) {
        expect(screen.getByText(capability)).toBeInTheDocument();
      }
    }
  });

  it("labels every secondary section as a not-yet-implemented feature, never as 'no results'", () => {
    render(<App />);
    const nav = getNav();
    for (const section of SECTIONS.filter((candidate) => candidate.id !== "home")) {
      fireEvent.click(
        within(nav).getByRole("button", { name: messages.sections[section.id].label }),
      );
      expect(screen.getAllByText(messages.states.notImplemented.label)).toHaveLength(1);
      expect(screen.queryByText(messages.states.noResults.label)).not.toBeInTheDocument();
    }
  });

  it("does not repeat an 'unavailable' message inside a secondary section", () => {
    render(<App />);
    fireEvent.click(
      within(getNav()).getByRole("button", { name: messages.sections.history.label }),
    );
    expect(screen.queryByText(/no disponible/i)).not.toBeInTheDocument();
  });

  it("exposes exactly one navigation button per section", () => {
    render(<App />);
    expect(within(getNav()).getAllByRole("button")).toHaveLength(SECTIONS.length);
  });

  it("offers a skip link to the main content", () => {
    render(<App />);
    expect(screen.getByRole("link", { name: messages.app.skipToContent })).toHaveAttribute(
      "href",
      "#main-content",
    );
  });

  it("shows the brand and the app version", () => {
    render(<App />);
    expect(screen.getByText(messages.app.name)).toBeInTheDocument();
    expect(screen.getByText(messages.app.version(__APP_VERSION__))).toBeInTheDocument();
  });
});
