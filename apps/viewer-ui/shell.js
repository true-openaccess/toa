export const platform = window.__TAURI__
  ? "desktop"
  : document.querySelector('meta[name="toa-web"]')
    ? "web"
    : "local"
export const shell = await import("./shells/" + platform + ".js")
