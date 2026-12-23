import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { TrayMenuView } from "./components/TrayMenuView";
import "./index.css";

const isTrayMode = new URLSearchParams(window.location.search).get("mode") === "tray";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{isTrayMode ? <TrayMenuView /> : <App />}</React.StrictMode>
);
