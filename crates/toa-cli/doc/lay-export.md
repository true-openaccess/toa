# Export a Laylark preview

Start with an ordinary local layout run. Export reads the files in place
and never fetches or publishes them.

```sh
toa lay assemble LAY -o run
toa lay export run --mode mixed -o local.json
toa lay export run --mode embed --json
toa lay export run --mode web -o web.json
```

- **Mixed** uses local directories with a file list and hashes. Keep the
  result on the same machine.
- **Embed** writes a JSON Lines record with `envelope` and
  `attachments_base64` to stdout. Redirect it for debugging or have the
  host decode each attachment into an ArrayBuffer for the Viewer.
- **Web** inlines UTF-8 text. Supply HTTPS URLs for GDS and other binary
  files. Neither web nor embed grants access to local paths.

## Optional URL overrides

Use `--map urls.json` with web or mixed. List only the files to override.

```json
{
  "ip/pad.gds": "https://example.org/ip/pad.gds",
  "tech.lyk": "https://example.org/tech.lyk"
}
```

```sh
toa lay export run --mode web --map urls.json -o web.json
```

Use a unique root-relative filename or a virtual path such as
`d0002/tech.lyk` from `toa lay export run --mode web -n`. A dry run lists
files and flags missing URLs without writing anything. Use `"text"` to
inline a text file explicitly. In mixed mode, overriding a file switches
its directory to web delivery, so other text in that directory is inlined
and any binary files there also need URLs.

Use direct HTTPS URLs without credentials, queries or fragments. Serve
the exact local bytes, including any generated netlists. Each file carries
its size and SHA-256. The Viewer checks downloads.

## What is included

Use a trusted run. Export includes module trees (except hidden entries),
staged netlists and GDS, and in-place netlists with their includes.
Check the list before sharing. Reassemble if dependencies change.

The `laylark.workspace_envelope` 0.1 carries `eval_config` as Laylark 0.2
JSON text. Pass that string to the runtime unchanged to preserve large
integers. The virtual workspace fits 512 files and 8 MiB including the
configuration. Configuration and file index each fit 64 KiB. Embedded
control text fits 4 MiB. Use a local build for larger designs.
