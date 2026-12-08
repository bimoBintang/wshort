import { useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { rpc } from "../api/rpc";
import type { CommandSpec } from "../api/types";

/** Command list and execution page. */
export function CommandsPage() {
  const [result, setResult] = useState<string>("");
  const list = useQuery({
    queryKey: ["commands"],
    queryFn: () => rpc<CommandSpec[]>("command.list", {}),
  });
  const word = useQuery({
    queryKey: ["word-status"],
    queryFn: () => rpc<{ available?: boolean }>("word.status", {}),
  });
  const wordAvailable = word.data?.available === true;

  const run = useMutation({
    mutationFn: async (id: string) => rpc("command.execute", { id, params: {} }),
    onSuccess: (res) => setResult(JSON.stringify(res, null, 2)),
    onError: (e: Error) => setResult(`Error: ${e.message}`),
  });

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Command</h1>
          <p className="muted">Daftar command terdaftar dan eksekusi manual.</p>
        </div>
      </div>

      <div className="grid2">
        <div className="card">
          <h3>Daftar command</h3>
          {list.isLoading && <p className="muted">Memuat...</p>}
          {list.error && <p className="error">{(list.error as Error).message}</p>}
          <table className="table">
            <thead><tr><th>ID</th><th>Kategori</th><th></th></tr></thead>
            <tbody>
              {(list.data ?? []).map((c) => {
                const disabled = !!c.mutatesDocument && !wordAvailable;
                return (
                  <tr key={c.id}>
                    <td><code>{c.id}</code></td>
                    <td>{c.category ?? "-"}{disabled ? " (butuh Word)" : ""}</td>
                    <td><button className="ghost" onClick={() => run.mutate(c.id)} disabled={disabled}>Jalankan</button></td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <div className="card">
          <h3>Hasil</h3>
          <pre className="pre">{result || "Belum ada eksekusi."}</pre>
        </div>
      </div>
    </div>
  );
}
