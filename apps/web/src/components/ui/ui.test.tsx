import { fireEvent, render, screen } from "@testing-library/react";
import { Inbox } from "lucide-react";
import { beforeAll, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import {
  Badge,
  Button,
  ConfirmButton,
  Dialog,
  Drawer,
  EmptyState,
  Input,
  PageHeader,
  Popover,
  Select,
  Skeleton,
  StatTile,
  Surface,
  Switch,
  Tabs,
  Textarea,
  Toast,
} from "./index";

describe("Aura Design System primitives", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en");
  });

  it("renders Button variants and loading accessibility attributes", () => {
    const onClick = vi.fn();
    const { rerender } = render(
      <Button variant="primary" size="md" onClick={onClick}>
        Save
      </Button>,
    );

    const btn = screen.getByRole("button", { name: "Save" });
    expect(btn).toBeEnabled();
    fireEvent.click(btn);
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(
      <Button variant="danger" size="sm" loading onClick={onClick}>
        Deleting
      </Button>,
    );
    const loadingBtn = screen.getByRole("button", { name: "Deleting" });
    expect(loadingBtn).toBeDisabled();
    expect(loadingBtn).toHaveAttribute("aria-busy", "true");
  });

  it("renders Input with accessible label, hint, and error state", () => {
    const { rerender } = render(
      <Input label="Project name" hint="Shown on Kanban board" placeholder="Aura" />,
    );

    const input = screen.getByLabelText("Project name");
    expect(input).toHaveAttribute("aria-describedby");
    expect(input).not.toHaveAttribute("aria-invalid");
    expect(screen.getByText("Shown on Kanban board")).toBeInTheDocument();

    rerender(<Input label="Project name" error="Required field" />);
    const errored = screen.getByLabelText("Project name");
    expect(errored).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByRole("alert")).toHaveTextContent("Required field");
  });

  it("renders Badge variants cleanly", () => {
    render(<Badge variant="success">Synced</Badge>);
    expect(screen.getByText("Synced")).toBeInTheDocument();
  });

  it("handles Dialog open/close, Escape key, and backdrop clicks", () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <Dialog
        open={false}
        onClose={onClose}
        title="Confirm action"
        description="Details here"
      >
        <p>Body</p>
      </Dialog>,
    );

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    rerender(
      <Dialog
        open
        onClose={onClose}
        title="Confirm action"
        description="Details here"
        footer={<Button variant="secondary">Cancel</Button>}
      >
        <p>Body</p>
      </Dialog>,
    );

    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(screen.getByText("Details here")).toBeInTheDocument();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);

    const closeBtn = screen.getByRole("button", { name: "Close dialog" });
    fireEvent.click(closeBtn);
    expect(onClose).toHaveBeenCalledTimes(2);

    // Click backdrop wrapper directly
    fireEvent.click(dialog.parentElement!);
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it("renders Toast status/alert semantics and dismiss control", () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <Toast open message="Saved" variant="info" onClose={onClose} />,
    );

    expect(screen.getByRole("status")).toHaveTextContent("Saved");
    fireEvent.click(screen.getByRole("button", { name: "Close notification" }));
    expect(onClose).toHaveBeenCalledTimes(1);

    rerender(<Toast open message="Failed" variant="error" />);
    expect(screen.getByRole("alert")).toHaveTextContent("Failed");
  });

  it("renders Skeleton and EmptyState primitives", () => {
    const { container } = render(
      <div>
        <Skeleton />
        <Skeleton lines={3} />
        <EmptyState
          icon={<Inbox className="h-5 w-5" />}
          title="No tasks yet"
          description="Create your first task to begin."
          action={<Button size="sm">New task</Button>}
        />
      </div>,
    );

    expect(container.querySelectorAll(".animate-pulse")).toHaveLength(4);
    expect(screen.getByText("No tasks yet")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "New task" })).toBeInTheDocument();
  });

  it("renders accessible Select, Textarea, and Switch primitives", () => {
    const onSelectChange = vi.fn();
    const onSwitchChange = vi.fn();
    render(
      <div>
        <Select label="Priority" error="Pick a valid option" onChange={onSelectChange}>
          <option value="low">Low</option>
          <option value="high">High</option>
        </Select>
        <Textarea label="Notes" hint="Optional details" placeholder="Type notes…" />
        <Switch aria-label="Mute sounds" checked={false} onCheckedChange={onSwitchChange} />
      </div>,
    );

    const select = screen.getByLabelText("Priority");
    expect(select).toHaveAttribute("aria-invalid", "true");
    fireEvent.change(select, { target: { value: "high" } });
    expect(onSelectChange).toHaveBeenCalledTimes(1);

    const notes = screen.getByLabelText("Notes");
    expect(notes).toHaveAttribute("aria-describedby");

    const toggle = screen.getByRole("switch", { name: "Mute sounds" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(toggle);
    expect(onSwitchChange).toHaveBeenCalledWith(true);
  });

  it("renders PageHeader with icon, title, subtitle, badges, and actions", () => {
    render(
      <PageHeader
        icon={<Inbox className="h-5 w-5" />}
        title="Unified Header"
        subtitle="Consistent description"
        badges={<Badge variant="info">2 active</Badge>}
        actions={<Button size="sm">Refresh</Button>}
      />,
    );

    expect(screen.getByRole("heading", { name: "Unified Header" })).toBeInTheDocument();
    expect(screen.getByText("Consistent description")).toBeInTheDocument();
    expect(screen.getByText("2 active")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Refresh" })).toBeInTheDocument();
  });

  it("renders Surface variants cleanly", () => {
    const { container } = render(
      <Surface variant="elevated" padding="lg" interactive>
        <span>Panel body</span>
      </Surface>,
    );
    expect(screen.getByText("Panel body")).toBeInTheDocument();
    expect(container.firstChild).toHaveClass("bg-aura-elevated");
  });

  it("handles Tabs selection and keyboard navigation", () => {
    const onChange = vi.fn();
    render(
      <Tabs
        ariaLabel="Sections"
        value="first"
        onChange={onChange}
        items={[
          { id: "first", label: "First" },
          { id: "second", label: "Second", badge: <Badge>3</Badge> },
        ]}
      />,
    );

    const firstTab = screen.getByRole("tab", { name: "First" });
    const secondTab = screen.getByRole("tab", { name: /Second/ });
    expect(firstTab).toHaveAttribute("aria-selected", "true");
    expect(secondTab).toHaveAttribute("aria-selected", "false");

    fireEvent.keyDown(firstTab, { key: "ArrowRight" });
    expect(onChange).toHaveBeenCalledWith("second");
  });

  it("handles Drawer open/close, Escape key, and backdrop clicks", () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <Drawer open={false} onClose={onClose} title="Inspector">
        <p>Details</p>
      </Drawer>,
    );
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    rerender(
      <Drawer open onClose={onClose} title="Inspector" description="Side panel">
        <p>Details</p>
      </Drawer>,
    );

    const drawer = screen.getByRole("dialog");
    expect(drawer).toHaveAttribute("aria-modal", "true");
    expect(screen.getByText("Side panel")).toBeInTheDocument();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.click(drawer.parentElement!);
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("handles Popover open state, Escape, and outside click", () => {
    const onOpenChange = vi.fn();
    render(
      <div>
        <button type="button">Outside</button>
        <Popover
          open
          onOpenChange={onOpenChange}
          ariaLabel="Quick menu"
          trigger={<Button size="sm">Menu</Button>}
        >
          <span>Menu item</span>
        </Popover>
      </div>,
    );

    expect(screen.getByRole("region", { name: "Quick menu" })).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onOpenChange).toHaveBeenCalledWith(false);

    fireEvent.mouseDown(screen.getByRole("button", { name: "Outside" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("requires two clicks on ConfirmButton before firing onConfirm", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmButton
        label="Delete"
        confirmLabel="Confirm?"
        onConfirm={onConfirm}
      />,
    );

    const btn = screen.getByRole("button", { name: "Delete" });
    fireEvent.click(btn);
    expect(onConfirm).not.toHaveBeenCalled();

    const confirmBtn = screen.getByRole("button", { name: "Confirm?" });
    expect(confirmBtn).toHaveAttribute("data-confirming", "true");
    fireEvent.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("renders StatTile in static, interactive, and loading states", () => {
    const onClick = vi.fn();
    const { rerender } = render(
      <StatTile label="Pending" value={12} accent="warning" hint="2 overdue" />,
    );
    expect(screen.getByText("Pending")).toBeInTheDocument();
    expect(screen.getByText("12")).toBeInTheDocument();
    expect(screen.getByText("2 overdue")).toBeInTheDocument();

    rerender(
      <StatTile label="Focus" value="45m" onClick={onClick} />,
    );
    fireEvent.click(screen.getByRole("button", { name: /Focus/ }));
    expect(onClick).toHaveBeenCalledTimes(1);

    const { container } = render(<StatTile label="Loading" value={0} loading />);
    expect(container.querySelectorAll(".animate-pulse").length).toBeGreaterThan(0);
  });
});
