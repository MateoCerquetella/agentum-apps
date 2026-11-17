// The macOS and Graphite themes are drawn in Apple's system font. A Mac has
// it; nothing else may, and Apple licenses it for its own platforms only, so
// it can't ship with the app. Asking for it by name elsewhere is worse than
// nothing: a desktop's font configuration substitutes whatever it likes for a
// missing family (on the user's Linux desktop every sans became JetBrains
// Mono), and the browser engine accepts the substitute.
//
// So off a Mac, Inter, the open face closest to SF Pro, is registered under a
// name only Eardrop uses, which the two themes list first. No system font is
// called that, so nothing can stand in for it. On a Mac the name is never
// registered, the browser skips it, and -apple-system gives the real SF Pro.
import inter400 from "@fontsource/inter/files/inter-latin-400-normal.woff2?url";
import inter500 from "@fontsource/inter/files/inter-latin-500-normal.woff2?url";
import inter600 from "@fontsource/inter/files/inter-latin-600-normal.woff2?url";
import inter700 from "@fontsource/inter/files/inter-latin-700-normal.woff2?url";

/** The family the macOS and Graphite themes list first; see above. */
export const SYSTEM_SANS_STAND_IN = "Eardrop System Sans";

export function registerSystemSansStandIn(): void {
  if (typeof document === "undefined" || typeof FontFace === "undefined") return;
  if (/Mac/.test(navigator.userAgent)) return;
  for (const [weight, url] of [
    ["400", inter400],
    ["500", inter500],
    ["600", inter600],
    ["700", inter700],
  ]) {
    const face = new FontFace(SYSTEM_SANS_STAND_IN, `url(${url}) format("woff2")`, { weight, style: "normal" });
    document.fonts.add(face);
    void face.load().catch(() => {});
  }
}
