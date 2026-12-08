import { useEffect, useState } from "react";
import { ShortcutsPage } from "./pages/ShortcutsPage";
import { CommandsPage } from "./pages/CommandsPage";
import { PresetsPage } from "./pages/PresetsPage";
import { ConfigPage } from "./pages/ConfigPage";
import { rpc } from "./api/rpc";

/** Navigation keys for the desktop shell. */
type Page = "shortcuts" | "commands" | "presets" | "config";

const pages: { key: Page; label: string }[] = [
  { key: "shortcuts", label: "Shortcut" },
  { key: "commands", label: "Command" },
  { key: "presets", label: "Preset" },
  { key: "config", label: "Config" },
];

type WordStatus = { available?: boolean; host?: string; capabilities?: Record<string, boolean> };

/** Root desktop application shell. */
export function App() {
  const [page, setPage] = useState<Page>("shortcuts");
  const [word, setWord] = useState<WordStatus | null>(null);

  useEffect(() => {
    void (async () => {
      try {
        const status = await rpc<WordStatus>("word.status", {});
        setWord(status);
      } catch {
        setWord({ available: false });
      }
    })();
  }, []);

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
        <div className="sidebar-foot">
          <div>Word: {word?.available ? "terhubung" : "tidak terhubung"}</div>
          <div style={{ marginTop: 4, opacity: 0.8 }}>Local-first · loopback API</div>
        </div>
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
