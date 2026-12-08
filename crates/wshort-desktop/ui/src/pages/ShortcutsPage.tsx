import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { rpc } from "../api/rpc";
import type { Binding } from "../api/types";

/** Shortcut management page (list / set / remove / detect conflicts). */
export function ShortcutsPage() {
  const qc = useQueryClient();
  const [id, setId] = useState("");
  const [chord, setChord] = useState("");
  const [command, setCommand] = useState("");
  const [message, setMessage] = useState<string | null>(null);

  const list = useQuery({
    queryKey: ["shortcuts"],
    queryFn: () => rpc<Binding[]>("shortcut.list", {}),
  });

  const conflicts = useQuery({
    queryKey: ["shortcut-conflicts"],
    queryFn: () => rpc<unknown[]>("shortcut.detectConflicts", {}),
  });

  const save = useMutation({
    mutationFn: async () => {
      return rpc("shortcut.set", {
        binding: {
          id,
          chord: { chord },
          command,
          scope: "application",
          source: "user",
          enabled: true,
        },
      });
    },
    onSuccess: () => {
      setMessage("Shortcut disimpan.");
      void qc.invalidateQueries({ queryKey: ["shortcuts"] });
      void qc.invalidateQueries({ queryKey: ["shortcut-conflicts"] });
    },
    onError: (e: Error) => setMessage(e.message),
  });

  const remove = useMutation({
    mutationFn: async (bindingId: string) => rpc("shortcut.remove", { id: bindingId }),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ["shortcuts"] });
      void qc.invalidateQueries({ queryKey: ["shortcut-conflicts"] });
    },
    onError: (e: Error) => setMessage(e.message),
  });

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Shortcut</h1>
          <p className="muted">Kelola binding shortcut. Normalisasi dilakukan oleh server.</p>
        </div>
      </div>

      <div className="card">
        <h3>Tambah / update binding</h3>
        <div className="form-row">
          <label>
            ID
            <input value={id} onChange={(e) => setId(e.target.value)} placeholder="user.bold" />
          </label>
          <label>
            Chord
            <input value={chord} onChange={(e) => setChord(e.target.value)} placeholder="Ctrl+Alt+1" />
          </label>
          <label>
            Command
            <input value={command} onChange={(e) => setCommand(e.target.value)} placeholder="document.noop" />
          </label>
          <div className="form-actions">
            <button className="primary" onClick={() => save.mutate()} disabled={!id || !chord || !command}>
              Simpan
            </button>
          </div>
        </div>
        {message && <p className="muted">{message}</p>}
      </div>

      <div className="grid2">
        <div className="card">
          <h3>Daftar shortcut</h3>
          {list.isLoading && <p className="muted">Memuat...</p>}
          {list.error && <p className="error">{(list.error as Error).message}</p>}
          <table className="table">
            <thead>
              <tr><th>ID</th><th>Chord</th><th>Command</th><th></th></tr>
            </thead>
            <tbody>
              {(list.data ?? []).map((b) => {
                const chordText = b.chord && "chord" in b.chord ? b.chord.chord : JSON.stringify(b.chord ?? "");
                return (
                  <tr key={b.id}>
                    <td>{b.id}</td>
                    <td><code>{chordText}</code></td>
                    <td>{b.command}</td>
                    <td><button className="ghost" onClick={() => remove.mutate(b.id)}>Hapus</button></td>
                  </tr>
                );
              })}
              {!list.isLoading && (list.data ?? []).length === 0 && (
                <tr><td colSpan={4} className="muted">Belum ada shortcut.</td></tr>
              )}
            </tbody>
          </table>
        </div>

        <div className="card">
          <h3>Konflik</h3>
          {conflicts.isLoading && <p className="muted">Memeriksa...</p>}
          {conflicts.error && <p className="error">{(conflicts.error as Error).message}</p>}
          {(conflicts.data ?? []).length === 0 && !conflicts.isLoading && (
            <p className="muted">Tidak ada konflik terdeteksi.</p>
          )}
          {(conflicts.data ?? []).length > 0 && (
            <pre className="pre">{JSON.stringify(conflicts.data, null, 2)}</pre>
          )}
        </div>
      </div>
    </div>
  );
}
