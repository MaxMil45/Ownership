import { hashFor } from "./router";

const TABS = [
  { path: "/funds", label: "Managers" },
  { path: "/funds/compare", label: "Compare quarters" },
  { path: "/funds/moves", label: "Moves across managers" },
];

/** The three Funds pages. A manager in view follows you to the comparison. */
export function FundTabs({ path, cik }: { path: string; cik?: string }) {
  return (
    <nav className="tabs" aria-label="Funds pages">
      {TABS.map((t) => (
        <a
          key={t.path}
          href={hashFor(t.path, t.path === "/funds/compare" ? { cik } : {})}
          aria-current={t.path === path ? "page" : undefined}
        >
          {t.label}
        </a>
      ))}
    </nav>
  );
}
