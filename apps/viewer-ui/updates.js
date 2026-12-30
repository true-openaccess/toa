import { t, esc } from "./lang.js"

export const homepage = "https://true-openaccess.github.io/toa/"
export const repository = "https://github.com/true-openaccess/toa"
export const releases = repository + "/releases"
const api = "https://api.github.com/repos/true-openaccess/toa/releases?per_page=30"
const prefix = "viewer-v"

// Only stable versions participate in update checks. Build metadata does not
// change precedence. Compare decimal components without floating-point loss.
function stable(version) {
  const match = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/.exec(version)
  return match?.slice(1, 4).map(BigInt)
}

export function compareVersions(a, b) {
  const left = stable(a)
  const right = stable(b)
  for (let i = 0; i < 3; i++) {
    if (left[i] !== right[i]) return left[i] > right[i] ? 1 : -1
  }
  return 0
}

export function newestRelease(list) {
  let newest = null
  for (const release of list) {
    if (!release || release.draft || release.prerelease) continue
    const tag = release.tag_name
    if (typeof tag !== "string" || !tag.startsWith(prefix)) continue
    const version = tag.slice(prefix.length)
    if (!stable(version)) continue
    if (!newest || compareVersions(version, newest.version) > 0)
      newest = { version, url: releases + "/tag/" + tag }
  }
  return newest
}

export async function checkUpdates(current, request = fetch, timeout = 15000) {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeout)
  const fallback = (status) => ({ status, url: releases })
  try {
    const response = await request(api, {
      headers: { Accept: "application/vnd.github+json" },
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    })
    if (!response.ok) {
      const limited = response.status === 429 || response.headers.get("x-ratelimit-remaining") === "0"
      return fallback(limited ? "updateLimited" : "updateFailed")
    }
    const list = await response.json()
    if (!Array.isArray(list)) return fallback("updateFailed")
    const latest = newestRelease(list)
    if (!latest) return fallback("updateMissing")
    const order = compareVersions(latest.version, current)
    if (order > 0) return { status: "updateAvailable", ...latest }
    return { status: order === 0 ? "updateCurrent" : "updateAhead", version: latest.version }
  } catch (error) {
    if (controller.signal.aborted) return fallback("updateTimeout")
    return fallback(error instanceof SyntaxError ? "updateFailed" : "updateOffline")
  } finally {
    clearTimeout(timer)
  }
}

export function updateContent(current, { status, version, url }) {
  const latest = version ? "<dt>" + t("latestVersion") + "</dt><dd>" + esc(version) + "</dd>" : ""
  const action = url
    ? '<a href="' + esc(url) + '" target="_blank" rel="noopener noreferrer">' +
      t(url === releases ? "allReleases" : "openRelease") + "</a>"
    : ""
  return (
    "<h3>" + t("updates") + "</h3><p>" + t(status) + "</p>" +
    "<dl><dt>" + t("currentVersion") + "</dt><dd>" + esc(current) + "</dd>" + latest + "</dl>" + action
  )
}
