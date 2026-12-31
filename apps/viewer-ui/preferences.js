const choices = { theme: ["system", "light", "dark"], lang: ["en", "zh"] }

export function preferences(host, embed = false) {
  const saved = { theme: "system", lang: "en" }

  function valid(key, value) {
    return Object.hasOwn(choices, key) && choices[key].includes(value)
  }

  if (!embed) {
    for (const key of Object.keys(saved)) {
      try {
        const value = host.localStorage.getItem("toa." + key)
        if (valid(key, value)) saved[key] = value
      } catch {
        // Storage may be disabled even when the page itself is available.
      }
    }
  }

  return {
    resolve(overrides = {}) {
      const result = { ...saved }
      for (const key of Object.keys(saved))
        if (valid(key, overrides[key])) result[key] = overrides[key]
      return result
    },
    save(key, value) {
      if (!valid(key, value)) return
      saved[key] = value
      if (!embed) {
        try {
          host.localStorage.setItem("toa." + key, value)
        } catch {
          // Keep the selection in memory for this session.
        }
      }
    },
  }
}

export function applyPreferences(doc, { theme, lang }) {
  doc.documentElement.lang = lang
  doc.documentElement.dataset.theme = doc.body.dataset.theme = theme
}
