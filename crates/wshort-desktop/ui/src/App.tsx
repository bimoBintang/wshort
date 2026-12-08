import { useState } from "react";
import { ShortcutsPage } from "./pages/ShortcutsPage";
import { CommandsPage } from "./pages/CommandsPage";
import { PresetsPage } from "./pages/PresetsPage";
import { ConfigPage } from "./pages/ConfigPage";

/** Navigation keys for the desktop shell. */
type Page = "shortcuts" | "commands" | "presets" | "config";

const pages: { key: Page; label: string }[] = [
  { key: "shortcuts", label: "Shortcut" },
  { key: "commands", label: "Command" },
  { key: "presets", label: "Preset" },
  { key: "config", label: "Config" },
];

/** Root desktop application shell. */
export function App() {
  const [page, setPage] = useState<Page>("shortcuts");

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-title">WShort</div>
          <div className="brand-sub">Desktop</div>
        </div>
        <nav className="nav">
          {pages.map((p) => (
            <button
              key={p.key}
              className={page === p.key ? "nav-item active" : "nav-item"}
              onClick={() => setPage(p.key)}
            >
              {p.label}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">Local-first · loopback API</div>
      </aside>
      <main className="main">
        {page === "shortcuts" && <ShortcutsPage />}
        {page === "commands" && <CommandsPage />}
        {page === "presets" && <PresetsPage />}
        {page === "config" && <ConfigPage />}
      </main>
    </div>
  );
}
