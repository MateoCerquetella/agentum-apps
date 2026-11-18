import React from "react";
import ReactDOM from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import App from "./App";
import { LiveWindow } from "./components/LiveWindow";
import { MeetingPrompt } from "./components/MeetingPrompt";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { applyCachedPalette } from "./lib/palette";
import { registerSystemSansStandIn } from "./lib/systemFont";
// Every typeface a theme can ask for, self-hosted via @fontsource — no external
// Google Fonts request, so the app renders offline and the CSP stays
// font-src 'self'. A theme picks one through --font-sans / --font-code; the
// others cost nothing at runtime because @font-face only fetches what a
// rendered glyph needs. Adding a theme with a new typeface means adding its
// package here AND in mockBoot.tsx.
//
// Hanken Grotesk (`warm`) — weights mirror the prototype: 400/500/600/700.
import "@fontsource/hanken-grotesk/400.css";
import "@fontsource/hanken-grotesk/500.css";
import "@fontsource/hanken-grotesk/600.css";
import "@fontsource/hanken-grotesk/700.css";
// DM Mono (`graphite`, commands only).
import "@fontsource/dm-mono/400.css";
// Wrayth display + data faces, self-hosted like the rest.
import "@fontsource/chakra-petch/400.css";
import "@fontsource/chakra-petch/500.css";
import "@fontsource/chakra-petch/600.css";
import "@fontsource/chakra-petch/700.css";
import "@fontsource/jetbrains-mono/400.css";
// `graphite`'s body face is SF Pro, requested through the system stack rather
// than bundled — it ships with macOS and cannot be redistributed.
import "./styles/globals.css";

// Before the first paint, not in an effect: the stored design is read over IPC,
// and a first frame without `data-palette` renders as `warm` whatever the user
// picked. See applyCachedPalette().
applyCachedPalette();

// The app window is opaque; only the live card and the meeting prompt are
// see-through. Setting it inline keeps the canvas painted even if a theme
// stylesheet hasn't loaded yet (a transparent app window shows the desktop).
if (window.__EARDROP_LIVE__ === undefined && window.__EARDROP_MEETING__ === undefined) {
  document.documentElement.style.background = "var(--color-canvas)";
  document.body.style.background = "var(--color-canvas)";
}
// Apple's system font for the macOS and Graphite themes, off a Mac.
registerSystemSansStandIn();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      {/* The floating live transcript's card and pill are told their note at creation. */}
      {window.__EARDROP_LIVE__ !== undefined ? (
        <LiveWindow />
      ) : window.__EARDROP_MEETING__ !== undefined ? (
        <MeetingPrompt />
      ) : (
        <BrowserRouter>
          <App />
        </BrowserRouter>
      )}
    </ErrorBoundary>
  </React.StrictMode>
);
