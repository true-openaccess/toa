const params = new URLSearchParams(location.hash.slice(1))
if (params.has("key")) {
  sessionStorage.setItem("toa-key", params.get("key"))
  history.replaceState(null, "", location.pathname + location.search)
}
export async function request(data) {
  const r = await fetch("/api", {
    method: "POST",
    headers: { "X-TOA-Key": sessionStorage.getItem("toa-key") || "", "Content-Type": "application/json" },
    body: JSON.stringify(data),
  })
  if (r.status === 403) throw Error("Invalid session")
  const result = await r.json()
  if (!r.ok) throw Error(result.error)
  return result
}
