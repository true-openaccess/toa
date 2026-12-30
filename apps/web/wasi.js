// Minimal WASI preview1 host for the offline Rust exporter. There is no
// host filesystem, network, environment or process access. A fresh instance
// is discarded after each projection. Only the run directory is writable.
export function sandbox(files) {
  const fs = new Map([
    ["/", null],
    ["/library", null],
  ])
  for (const [name, data] of files) {
    const path = "/library/" + name
    for (const match of path.matchAll(/\//g)) if (match.index) fs.set(path.slice(0, match.index), null)
    fs.set(path, data)
  }
  const handles = new Map([[3, { path: "/" }]])
  let memory,
    serial = 4
  const bytes = (p, n) => new Uint8Array(memory.buffer, p, n)
  const view = () => new DataView(memory.buffer)
  const get = (p) => view().getUint32(p, true)
  const put = (p, n) => view().setUint32(p, n, true)
  const wide = (p, n) => view().setBigUint64(p, BigInt(n), true)
  function resolve(fd, p, n) {
    const parts = handles.get(fd).path.split("/").filter(Boolean)
    for (const part of new TextDecoder().decode(bytes(p, n)).split("/")) {
      if (part === "..") parts.pop()
      else if (part && part !== ".") parts.push(part)
    }
    return "/" + parts.join("/")
  }
  const writable = (path) => path === "/run" || path.startsWith("/run/")
  function stat(path, p) {
    if (!fs.has(path)) return 44
    bytes(p, 64).fill(0)
    bytes(p + 16, 1)[0] = fs.get(path) === null ? 3 : 4
    wide(p + 24, 1)
    wide(p + 32, fs.get(path)?.length || 0)
    return 0
  }
  function io(fd, p, n, out, write) {
    const h = handles.get(fd)
    if (!h && fd > 2) return 8
    let count = 0
    for (let i = 0; i < n; i++, p += 8) {
      const data = bytes(get(p), get(p + 4))
      if (!h) {
        count += data.length
        continue
      }
      const src = fs.get(h.path)
      if (write) {
        if (!writable(h.path)) return 63
        const next = new Uint8Array(Math.max(src.length, h.pos + data.length))
        next.set(src)
        next.set(data, h.pos)
        fs.set(h.path, next)
        count += data.length
        h.pos += data.length
      } else {
        const chunk = src.subarray(h.pos, h.pos + data.length)
        data.set(chunk)
        count += chunk.length
        h.pos += chunk.length
      }
    }
    put(out, count)
    return 0
  }
  const wasi = {
    random_get(p, n) {
      crypto.getRandomValues(bytes(p, n))
      return 0
    },
    environ_get() {
      return 0
    },
    environ_sizes_get(p, n) {
      put(p, 0)
      put(n, 0)
      return 0
    },
    clock_time_get(id, precision, p) {
      wide(p, BigInt(Date.now()) * 1000000n)
      return 0
    },
    fd_prestat_get(fd, p) {
      if (fd !== 3) return 8
      put(p, 0)
      put(p + 4, 1)
      return 0
    },
    fd_prestat_dir_name(fd, p) {
      bytes(p, 1)[0] = 47
      return 0
    },
    fd_close(fd) {
      handles.delete(fd)
      return 0
    },
    fd_fdstat_get(fd, p) {
      const h = handles.get(fd)
      if (!h && fd > 2) return 8
      bytes(p, 24).fill(0)
      bytes(p, 1)[0] = !h ? 2 : fs.get(h.path) === null ? 3 : 4
      wide(p + 8, 0x3fffffffn)
      wide(p + 16, 0x3fffffffn)
      return 0
    },
    fd_filestat_get(fd, p) {
      return stat(handles.get(fd)?.path, p)
    },
    path_filestat_get(fd, flags, p, n, out) {
      return stat(resolve(fd, p, n), out)
    },
    path_readlink() {
      return 28
    },
    path_open(fd, flags, p, n, oflags, r, i, f, out) {
      const path = resolve(fd, p, n)
      if (fs.has(path) && oflags & 4) return 20
      if (!fs.has(path)) {
        if (!(oflags & 1)) return 44
        if (!writable(path)) return 63
        fs.set(path, new Uint8Array())
      }
      if (oflags & 2 && fs.get(path) !== null) return 54
      handles.set(serial, { path, pos: 0 })
      put(out, serial++)
      return 0
    },
    fd_read(fd, p, n, out) {
      return io(fd, p, n, out, false)
    },
    fd_write(fd, p, n, out) {
      return io(fd, p, n, out, true)
    },
    fd_readdir(fd, p, n, cookie, out) {
      const base = handles.get(fd).path.replace(/\/$/, "") + "/"
      const keys = [...fs.keys()].filter(
        (k) => k.startsWith(base) && k !== base && !k.slice(base.length).includes("/"),
      )
      let used = 0
      for (let i = Number(cookie); i < keys.length; i++) {
        const name = new TextEncoder().encode(keys[i].slice(base.length))
        if (used + 24 + name.length > n) {
          used = n
          break
        }
        wide(p, i + 1)
        wide(p + 8, i + 1)
        put(p + 16, name.length)
        put(p + 20, fs.get(keys[i]) === null ? 3 : 4)
        bytes(p + 24, name.length).set(name)
        used += 24 + name.length
        p += 24 + name.length
      }
      put(out, used)
      return 0
    },
    path_create_directory(fd, p, n) {
      const path = resolve(fd, p, n)
      if (fs.has(path)) return 20
      if (!writable(path)) return 63
      fs.set(path, null)
      return 0
    },
    path_rename(fd, p, n, other, q, m) {
      const a = resolve(fd, p, n),
        b = resolve(other, q, m)
      if (!writable(a) || !writable(b)) return 63
      if (!fs.has(a)) return 44
      fs.set(b, fs.get(a))
      fs.delete(a)
      return 0
    },
    path_unlink_file(fd, p, n) {
      const path = resolve(fd, p, n)
      return !writable(path) ? 63 : fs.delete(path) ? 0 : 44
    },
    path_remove_directory(fd, p, n) {
      return wasi.path_unlink_file(fd, p, n)
    },
    proc_exit(code) {
      throw Error("Wasm exited " + code)
    },
  }
  return {
    imports: { wasi_snapshot_preview1: wasi },
    attach(m) {
      memory = m
    },
  }
}
