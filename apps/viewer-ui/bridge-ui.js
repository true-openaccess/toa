import { t } from "./lang.js"

export function manageAgent(connection, popup, change, fail) {
  const action = (id, label) => '<button data-bridge="' + id + '">' + t(label) + "</button>"
  const address = connection && "127.0.0.1:" + connection.port
  const controls = connection
    ? "<p><code>" +
      address +
      '</code></p><label>Bearer Key <input readonly type="password"></label>' +
      '<label><input type="checkbox"> ' +
      t("showKey") +
      "</label>" +
      '<div class="actions">' +
      action("command", "copyCommand") +
      action("instructions", "copyInstructions") +
      "</div><p>" +
      t("bridgeWarning") +
      '</p><div class="actions">' +
      action("rotate", "rotateKey") +
      action("stop", "stopBridge") +
      "</div>"
    : action("start", "startBridge")
  popup(
    '<div class="bridge"><h3>' +
      t("connectAgent") +
      "</h3><p>" +
      t("bridgeInfo") +
      "</p>" +
      controls +
      '<p role="status"></p></div>',
  )
  const box = document.querySelector(".bridge")
  if (connection) {
    const input = box.querySelector("input")
    input.value = connection.key
    box.querySelector('[type="checkbox"]').onchange = (event) => {
      input.type = event.target.checked ? "text" : "password"
    }
  }
  box.onclick = async (event) => {
    const id = event.target.dataset.bridge
    if (!id) return
    try {
      if (id === "command" || id === "instructions") {
        const { port, key } = connection
        const text =
          id === "command"
            ? "toa-viewer --agent-exec --port " + port + " --key " + key + " state"
            : "Connect to TOA Viewer on " +
              address +
              ". Set TOA_AGENT_KEY to " +
              key +
              " in your process environment. Keep the key private. Run toa-viewer --agent-exec --port " +
              port +
              " commands to discover the available operations. Use open --arg path=INPUT to load a library directly."
        await navigator.clipboard.writeText(text)
        box.querySelector('[role="status"]').textContent = t("copied")
      } else {
        event.target.disabled = true
        await change(id)
      }
    } catch (error) {
      fail(error)
    }
  }
}
