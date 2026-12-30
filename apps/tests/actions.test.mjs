import test from "node:test"
import assert from "node:assert/strict"
import { launchFeedback, saveExport } from "../viewer-ui/actions.js"

test("launch success is silent and failed viewer launches keep the folder action", () => {
  const result = { program: "Viewer", path: "a&b/library.rnl.json", extension: ".rnl" }
  assert.equal(launchFeedback("open_file", null), "")
  assert.equal(launchFeedback("open", { ...result, launched: true }), "")
  for (const error of [null, "start <failed>"]) {
    const html = launchFeedback("open", { ...result, launched: false, error })
    assert.match(html, /a&amp;b\/library\.rnl\.json/)
    assert.match(html, /data-do="handoff_folder"/)
    assert.ok(html.includes(error ? "start &lt;failed&gt;" : ".rnl"))
  }
})

test("Save As is invoked synchronously, before export, for either JSON format", async () => {
  for (const [mode, name] of [
    ["rnl", "library.rnl.json"],
    ["embed", "workspace-envelope.json"],
  ]) {
    const steps = []
    const host = {
      async showSaveFilePicker(options) {
        steps.push("picker")
        assert.equal(options.suggestedName, name)
        assert.deepEqual(options.types[0].accept, { "application/json": [".json"] })
        return {
          async createWritable() {
            return {
              async write(text) {
                steps.push("write")
                assert.deepEqual(JSON.parse(text), { mode })
              },
              async close() {
                steps.push("close")
              },
            }
          },
        }
      },
    }
    const saving = saveExport(
      { mode },
      async (q) => {
        steps.push("export")
        return { data: q }
      },
      host,
    )
    assert.deepEqual(steps, ["picker"])
    await saving
    assert.deepEqual(steps, ["picker", "export", "write", "close"])
  }
})

test("cancelling the picker neither exports nor downloads; other errors propagate", async () => {
  const cancelled = {
    showSaveFilePicker() {
      throw new DOMException("cancelled", "AbortError")
    },
  }
  await saveExport({ mode: "rnl" }, assert.fail, cancelled, assert.fail)
  await assert.rejects(
    saveExport(
      {},
      assert.fail,
      {
        showSaveFilePicker() {
          throw Error("denied")
        },
      },
      assert.fail,
    ),
    /denied/,
  )
  const broken = {
    showSaveFilePicker: () => ({
      createWritable: () => ({
        write() {
          throw Error("disk full")
        },
      }),
    }),
  }
  await assert.rejects(
    saveExport({}, () => ({ data: {} }), broken, assert.fail),
    /disk full/,
  )
})

test("only an unavailable picker falls back to a regular download", async () => {
  const result = { data: { format: 3 }, name: "library.rnl.json" }
  let saved
  await saveExport(
    { mode: "rnl" },
    async () => result,
    {},
    (data, name) => {
      saved = { data, name }
    },
  )
  assert.deepEqual(saved, result)
})
