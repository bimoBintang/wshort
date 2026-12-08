import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { rpc } from "../api/rpc";
import type { Preset } from "../api/types";

/** Preset list/apply/remove page. */
export function PresetsPage() {
  const qc = useQueryClient();
  const [message, setMessage] = useState("");

  const list = useQuery({
    queryKey: ["presets"],
    queryFn: () => rpc<Preset[]>("preset.list", {}),
  });

  const apply = useMutation({
    mutationFn: async (id: string) =>
      rpc("preset.apply", { id, idempotencyKey: `ui-${id}-${Date.now()}` }),
    onSuccess: () => { setMessage("Preset diterapkan."); void qc.invalidateQueries({ queryKey: ["presets"] }); },
    onError: (e: Error) => setMessage(e.message),
  });

  const remove = useMutation({
    mutationFn: async (id: string) => rpc("preset.remove", { id }),
    onSuccess: () => { setMessage("Preset dihapus."); void qc.invalidateQueries({ queryKey: ["presets"] }); },
    onError: (e: Error) => setMessage(e.message),
  });

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Preset</h1>
          <p className="muted">Preset config+shortcut yang tersimpan di storage lokal.</p>
        </div>
      </div>
      <div className="card">
        {message && <p className="muted">{message}</p>}
        {list.isLoading && <p className="muted">Memuat...</p>}
        {list.error && <p className="error">{(list.error as Error).message}</p>}
        <table className="table">
          <thead><tr><th>ID</th><th>Nama</th><th></th></tr></thead>
          <tbody>
            {(list.data ?? []).map((p) => (
              <tr key={p.id}>
                <td><code>{p.id}</code></td>
                <td>{p.name}</td>
                <td className="actions">
                  <button className="ghost" onClick={() => apply.mutate(p.id)}>Apply</button>
                  <button className="ghost danger" onClick={() => remove.mutate(p.id)}>Hapus</button>
                </td>
              </tr>
            ))}
            {!list.isLoading && (list.data ?? []).length === 0 && (
              <tr><td colSpan={3} className="muted">Belum ada preset.</td></tr>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
