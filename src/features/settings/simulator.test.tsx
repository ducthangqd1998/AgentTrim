import { act, fireEvent, render, screen } from "@testing-library/preact";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { emptyPolicy, type Policy, type Simulation } from "../../inventory";
import { CleanupSimulator } from "./CleanupSimulator";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const mib = 1024 ** 2;
const result = (
  selected: number,
  patch: Partial<Simulation> = {},
): Simulation => ({
  before: String(100 * mib),
  after: String((100 - selected * 10) * mib),
  selected,
  selectedBytes: String(selected * 10 * mib),
  kept: { newest: 3, pinned: 1 },
  overCap: false,
  keepNewest: 3,
  ...patch,
});

async function settle() {
  await act(async () => {
    vi.advanceTimersByTime(300);
  });
  await act(async () => {});
}

function show(
  simulate: (
    scanId: number,
    provider: "codex",
    policy: Policy,
    keep: number,
  ) => Promise<Simulation>,
  extra: { scheduled?: boolean; saved?: Policy } = {},
) {
  const onSave = vi.fn(async () => {});
  const onReview = vi.fn();
  render(
    <CleanupSimulator
      providers={["codex"]}
      scanId={4}
      policyOf={() => extra.saved ?? emptyPolicy}
      scheduled={extra.scheduled ?? false}
      simulate={simulate as never}
      onSave={onSave}
      onReview={onReview}
    />,
  );
  return { onSave, onReview };
}

const days = () => screen.getByLabelText("Older than (days)");

it("tries the draft without saving and explains what stays", async () => {
  const simulate = vi.fn(async () => result(2, { overCap: true }));
  const { onSave } = show(simulate);
  fireEvent.input(days(), { target: { value: "30" } });
  await settle();
  expect(simulate).toHaveBeenLastCalledWith(
    4,
    "codex",
    { maxAgeDays: 30, maxMib: null },
    3,
  );
  expect(screen.getByText("100 MiB → 80 MiB")).toBeTruthy();
  expect(
    screen.getByText(/3 among the newest of their project, 1 pinned/),
  ).toBeTruthy();
  expect(screen.getByText(/size limit cannot be reached/)).toBeTruthy();
  expect(onSave).not.toHaveBeenCalled();
});

it("an older answer never replaces the answer to a newer draft", async () => {
  const pending: ((value: Simulation) => void)[] = [];
  show(() => new Promise((resolve) => pending.push(resolve)));
  fireEvent.input(days(), { target: { value: "30" } });
  await settle();
  fireEvent.input(days(), { target: { value: "60" } });
  await settle();
  await act(async () => pending[1](result(1)));
  await act(async () => pending[0](result(5)));
  expect(
    screen.getByText(/1 conversation \(10 MiB\) would be removed/),
  ).toBeTruthy();
  expect(screen.queryByText(/5 conversations/)).toBeNull();
});

it("reset keeps the saved rule, save stores it, and review waits for a save", async () => {
  const { onSave, onReview } = show(async () => result(1), {
    scheduled: true,
    saved: { maxAgeDays: 90, maxMib: null },
  });
  await settle();
  expect(days()).toHaveProperty("value", "90");
  fireEvent.input(days(), { target: { value: "30" } });
  expect(
    screen.getByText(/saving changes what the next scheduled run deletes/),
  ).toBeTruthy();
  const review = screen.getByRole("button", { name: "Review saved rule…" });
  expect(review).toHaveProperty("disabled", true);
  fireEvent.click(screen.getByRole("button", { name: "Reset" }));
  expect(days()).toHaveProperty("value", "90");
  expect(onSave).not.toHaveBeenCalled();
  fireEvent.click(review);
  expect(onReview).toHaveBeenCalledWith("codex");

  fireEvent.input(days(), { target: { value: "30" } });
  fireEvent.click(screen.getByRole("button", { name: "Save as rule" }));
  await act(async () => {});
  expect(onSave).toHaveBeenCalledWith("codex", {
    maxAgeDays: 30,
    maxMib: null,
  });
});

it("refuses bad numbers and marks a custom keep count as try-only", async () => {
  const simulate = vi.fn(async () => result(0));
  show(simulate);
  fireEvent.input(days(), { target: { value: "0" } });
  await settle();
  expect(screen.getByText(/Enter whole numbers/)).toBeTruthy();
  expect(simulate).not.toHaveBeenCalled();
  fireEvent.input(days(), { target: { value: "" } });
  fireEvent.input(screen.getByLabelText("Keep newest per project"), {
    target: { value: "1" },
  });
  await settle();
  expect(simulate).toHaveBeenLastCalledWith(4, "codex", emptyPolicy, 1);
  expect(screen.getByText(/for trying only/)).toBeTruthy();
});
