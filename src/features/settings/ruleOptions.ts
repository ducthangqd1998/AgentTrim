import type { Policy, ProjectRule } from "../../inventory";
import { SelectOption } from "../../components/Dropdown";

export const ageChoices = [7, 14, 30, 60, 90, 180, 365];

export const sizeChoices = [1, 2, 5, 10, 20, 50, 100];

export const ageLabel = (days: number) =>
  days === 365 ? "1 year" : `${days} ${days === 1 ? "day" : "days"}`;

export const sizeLabel = (mib: number) =>
  mib % 1024 === 0 ? `${mib / 1024} GiB` : `${mib} MiB`;

export const ageOptions: readonly SelectOption<string>[] = [
  { value: "off", label: "Never" },
  ...ageChoices.map((days) => ({ value: String(days), label: ageLabel(days) })),
];

export const sizeOptions: readonly SelectOption<string>[] = [
  { value: "off", label: "No limit" },
  ...sizeChoices.map((gib) => ({
    value: String(gib * 1024),
    label: sizeLabel(gib * 1024),
  })),
];

export const isActive = (policy: Policy) =>
  policy.maxAgeDays !== null || policy.maxMib !== null;

/** A project rule as a dropdown value: "rules", "keep", or "age:30". */
export const ruleValue = (rule: ProjectRule | null) =>
  !rule ? "rules" : rule.kind === "keep" ? "keep" : `age:${rule.days}`;

export const parseRuleValue = (value: string): ProjectRule | null =>
  value === "rules"
    ? null
    : value === "keep"
      ? { kind: "keep" }
      : { kind: "maxAge", days: Number(value.slice(4)) };

export const projectRuleOptions: readonly SelectOption<string>[] = [
  { value: "rules", label: "Follow rules" },
  { value: "keep", label: "Always keep" },
  ...ageChoices.map((days) => ({
    value: `age:${days}`,
    label: `Delete after ${ageLabel(days)}`,
  })),
];

export function projectOptionsWithPolicy(
  policy: Policy,
): readonly SelectOption<string>[] {
  const parts: string[] = [];
  if (policy.maxAgeDays !== null) parts.push(ageLabel(policy.maxAgeDays));
  if (policy.maxMib !== null) parts.push(sizeLabel(policy.maxMib));
  const inherited = parts.length ? parts.join(", ") : "Off";
  return [
    { value: "rules", label: `Follow rules (${inherited})` },
    ...projectRuleOptions.slice(1),
  ];
}
