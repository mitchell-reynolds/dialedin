// Cmd+= and Cmd+- make everything larger or smaller, Cmd+0 resets it, and the
// app remembers the size. A browser does this by itself, so this is for the app.

import { isTauri } from "./backend";

const SIZES = [0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];

async function zoomTo(size: number) {
  localStorage.setItem("zoom", String(size));
  document.documentElement.style.setProperty("--zoom", String(size));
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  await getCurrentWebview().setZoom(size);
}

export function startZoom() {
  if (!isTauri) return;
  const saved = () => Number(localStorage.getItem("zoom")) || 1;
  if (saved() !== 1) void zoomTo(saved());
  window.addEventListener("keydown", (e) => {
    if (!(e.metaKey || e.ctrlKey)) return;
    let size: number | undefined;
    if (e.key === "=" || e.key === "+") size = SIZES.find((z) => z > saved());
    else if (e.key === "-") size = SIZES.filter((z) => z < saved()).pop();
    else if (e.key === "0") size = 1;
    else return;
    e.preventDefault();
    if (size) void zoomTo(size);
  });
}
