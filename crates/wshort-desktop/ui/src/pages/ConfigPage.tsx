import { useState } from "react";
import { useMutation } from "@tanstack/react-query";
import { rpc } from "../api/rpc";

/** Config export/import/reset page. */
export function ConfigPage() {
  const [text, setText] = useState("");

  const exportConfig = useMutation({
    mutationFn: async () => rpc<{ blobBase64: string }>("config.export", { includePlugins: false }),
    onSuccess: (res) => setText(res.blobBase64),
    onError: (e: Error) => setText(`Error: ${e.message}`),
  });

  const reset = useMutation({
    mutationFn: async () => rpc("config.reset", {}),
    onSuccess: () => setText("Config direset ke default."),
    onError: (e: Error) => setText(`Error: ${e.message}`),
  });

  const importConfig = useMutation({
    mutationFn: async () => rpc("config.import", { blobBase64: text.trim(), dryRun: true }),
    onSuccess: (res) => setText(JSON.stringify(res, null, 2)),
    onError: (e: Error) => setText(`Error: ${e.message}`),
  });

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Config</h1>
          <p className="muted">Export/import/reset config. (config.get/set RPC menyusul.)</p>
        </div>
        <div className="actions">
          <button className="ghost" onClick={() => exportConfig.mutate()}>Export</button>
          <button className="ghost" onClick={() => importConfig.mutate()} disabled={!text.trim()}>Dry-run import</button>
          <button className="ghost danger" onClick={() => reset.mutate()}>Reset default</button>
        </div>
      </div>
      <div className="card">
        <h3>Blob / hasil</h3>
        <textarea
          className="textarea"
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Hasil export (base64 zip) atau paste blob untuk dry-run import..."
        />
      </div>
    </div>
  );
}
