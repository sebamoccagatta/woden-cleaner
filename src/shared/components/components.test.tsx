import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Activity } from "lucide-react";
import { describe, expect, it, vi } from "vitest";
import {
  Badge,
  BrandMark,
  Button,
  Card,
  EmptyState,
  PAGE_TITLE_ID,
  PageHeader,
  ProgressBar,
  StatusIndicator,
} from "./index";
import { messages } from "../i18n";

describe("Button", () => {
  it("does not fire onClick when disabled", async () => {
    const onClick = vi.fn();
    render(
      <Button disabled onClick={onClick}>
        Analizar
      </Button>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Analizar" }));
    expect(onClick).not.toHaveBeenCalled();
  });

  it("defaults to type=button so it never submits a surrounding form", () => {
    render(<Button>Aceptar</Button>);
    expect(screen.getByRole("button", { name: "Aceptar" })).toHaveAttribute("type", "button");
  });

  it("hides the decorative icon from assistive tech", () => {
    const { container } = render(<Button icon={Activity}>Ver</Button>);
    expect(container.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
  });
});

describe("Card", () => {
  it("labels the section with its title", () => {
    render(
      <Card title="Almacenamiento">
        <p>contenido</p>
      </Card>,
    );
    expect(screen.getByRole("region", { name: "Almacenamiento" })).toBeInTheDocument();
  });
});

describe("PageHeader", () => {
  it("renders the title as the focusable page heading and an optional aside", () => {
    render(<PageHeader title="Inicio" description="Resumen" aside={<span>estado</span>} />);
    const heading = screen.getByRole("heading", { level: 1, name: "Inicio" });
    expect(heading).toHaveAttribute("id", PAGE_TITLE_ID);
    expect(heading).toHaveAttribute("tabindex", "-1");
    expect(screen.getByText("estado")).toBeInTheDocument();
  });
});

describe("BrandMark", () => {
  it("keeps the name for assistive tech when collapsed", () => {
    render(<BrandMark name="Woden" product="Cleaner" collapsible />);
    expect(screen.getByText("Woden").parentElement).toHaveClass("sr-only");
  });
});

describe("Badge and StatusIndicator", () => {
  it("renders the badge text", () => {
    render(<Badge tone="warning">Beta</Badge>);
    expect(screen.getByText("Beta")).toBeInTheDocument();
  });

  it("keeps the status label available when visually hidden", () => {
    render(<StatusIndicator status="idle" label="Motor no disponible" hideLabel />);
    expect(screen.getByText("Motor no disponible")).toHaveClass("sr-only");
  });
});

describe("ProgressBar", () => {
  it("never renders a fake value when the data is unavailable", () => {
    render(<ProgressBar label="Disco" value={null} unavailableText="Sin datos" />);
    expect(screen.getByText("Sin datos")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
  });

  it("exposes a clamped value when data is available", () => {
    render(<ProgressBar label="Disco" value={150} max={100} unavailableText="Sin datos" />);
    const bar = screen.getByRole("progressbar", { name: "Disco" });
    expect(bar).toHaveAttribute("aria-valuenow", "100");
    expect(bar).toHaveAttribute("aria-valuemax", "100");
  });
});

describe("EmptyState kinds", () => {
  it.each([
    ["notImplemented", messages.states.notImplemented.label],
    ["notAnalyzed", messages.states.notAnalyzed.label],
    ["noResults", messages.states.noResults.label],
  ] as const)("labels the %s state so the three reasons never look alike", (kind, label) => {
    render(<EmptyState kind={kind} icon={Activity} title="Título" />);
    expect(screen.getByText(label)).toBeInTheDocument();
  });

  it("shows exactly one state label", () => {
    render(<EmptyState kind="notAnalyzed" icon={Activity} title="Título" />);
    const labels = Object.values(messages.states).map((state) => state.label);
    expect(labels.filter((label) => screen.queryByText(label))).toHaveLength(1);
  });
});

describe("EmptyState", () => {
  it("renders title, description and optional action", () => {
    render(
      <EmptyState
        kind="notImplemented"
        icon={Activity}
        title="Sin actividad"
        description="Aparecerá aquí."
        action={<button type="button">Volver</button>}
      />,
    );
    expect(screen.getByText("Sin actividad")).toBeInTheDocument();
    expect(screen.getByText("Aparecerá aquí.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Volver" })).toBeInTheDocument();
  });
});
