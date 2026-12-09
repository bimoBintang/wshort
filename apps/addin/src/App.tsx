import { useMemo, useState } from "react";
import { WShortApiClient } from "./api";

type CommandSpec = { id: string; title?: string; category?: string; permission?: string; mutatesDocument?: boolean };
type WordStatus = { available?: boolean; host?: string; capabilities?: Record<string, boolean> };

/** WShort Word add-in task pane (scaffold). */
export function App() {
  const [baseUrl, setBaseUrl] = useState("http://127.0.0.1:17890");
  const [code, setCode] = useState("");
  const [token, setToken] = useState("");
  const [status, setStatus] = useState<string>("Belum terhubung.");
  const [wordStatus, setWordStatus] = useState<WordStatus | null>(null);
  const [commands, setCommands] = useState<CommandSpec[]>([]);
  const [result, setResult] = useState("");

  const client = useMemo(() => new WShortApiClient(baseUrl), [baseUrl]);
  const wordAvailable = wordStatus?.available === true;

  async function doPair() {
    try {
      setStatus("Pairing...");
      const t = await client.pair(code);
      setToken(t);
      setStatus("Terhubung. Token diterima.");
    } catch (e) {
      setStatus(`Gagal pairing: ${(e as Error).message}`);
    }
  }

  async function refresh() {
    try {
      if (token) client.setToken(token);
      const ws = await client.call<WordStatus>("word.status", {});
      const cmds = await client.call<CommandSpec[]>("command.list", {});
      setWordStatus(ws);
      setCommands(cmds);
      setStatus(ws.available ? "Word terhubung." : "API terhubung, tapi Word belum tersedia.");
    } catch (e) {
      setStatus(`Error: ${(e as Error).message}`);
    }
  }

  async function runCommand(cmd: CommandSpec) {
    if (cmd.mutatesDocument && !wordAvailable) {
      setResult("Word belum terhubung; command dokumen dinonaktifkan.");
      return;
    }
    try {
      const res = await client.call("command.execute", { id: cmd.id, params: {} });
      setResult(JSON.stringify(res, null, 2));
    } catch (e) {
      setResult(`Error: ${(e as Error).message}`);
    }
  }

  return (
    <div className="app">
      <header>
        <h1>WShort</h1>
        <p className="muted">Add-in scaffold (Office.js task pane) → local API.</p>
      </header>

      <section className="card">
        <h3>Koneksi</h3>
        <label>Base URL API
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} />
        </label>
        <label>Kode pairing (6 digit)
          <input value={code} onChange={(e) => setCode(e.target.value)} placeholder="123456" />
        </label>
        <div className="row">
          <button onClick={doPair}>Pair</button>
          <button className="secondary" onClick={refresh} disabled={!token}>Refresh</button>
        </div>
        <p className="muted">{status}</p>
        {token && <p className="muted">Token disimpan di memori sesi (tidak ditulis log).</p>}
      </section>

      <section className="card">
        <h3>Word status</h3>
        <p className="muted">
          Status: {wordStatus ? (wordAvailable ? "tersedia" : "tidak tersedia") : "belum dicek"}
        </p>
        <pre>{wordStatus ? JSON.stringify(wordStatus, null, 2) : "Belum ada data."}</pre>
      </section>

      <section className="card">
        <h3>Commands</h3>
        {commands.length === 0 && <p className="muted">Belum ada data.</p>}
        <ul className="list">
          {commands.map((c) => {
            const disabled = !!c.mutatesDocument && !wordAvailable;
            return (
              <li key={c.id}>
                <span>
                  <code>{c.id}</code> <small>{c.category ?? ""}</small>
                  {disabled ? <small> (butuh Word)</small> : null}
                </span>
                <button className="secondary" onClick={() => runCommand(c)} disabled={disabled}>Run</button>
              </li>
            );
          })}
        </ul>
      </section>

      <section className="card">
        <h3>Hasil</h3>
        <pre>{result || "Belum ada eksekusi."}</pre>
      </section>
    </div>
  );
}
