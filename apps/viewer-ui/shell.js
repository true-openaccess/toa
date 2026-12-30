export const platform = window.__TAURI__
  ? "desktop"
  : new URLSearchParams(location.search).get("shell") === "panel"
    ? "panel"
    : "web"
export const shell = await import("./shells/" + platform + ".js")
