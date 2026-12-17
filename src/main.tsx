import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles/tokens.css";
import "./styles/glassmorphism.css";
import { installCopyable } from "./services/copyable";
import { applyCursorTheme, readCursorTheme } from "./state/cursorTheme";

installCopyable();
applyCursorTheme(readCursorTheme());

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
