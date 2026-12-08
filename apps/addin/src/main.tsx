import React from "react";
import ReactDOM from "react-dom/client";
import { App } from "./App";
import "./styles.css";

const root = ReactDOM.createRoot(document.getElementById("root")!);

function render() {
  root.render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}

// Office.js may be present in Word; in browser dev we still render.
declare const Office: { onReady?: (cb: () => void) => void } | undefined;
if (typeof Office !== "undefined" && Office?.onReady) {
  Office.onReady(() => render());
} else {
  render();
}
