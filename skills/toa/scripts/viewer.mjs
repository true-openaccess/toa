#!/usr/bin/env node
// SPDX-License-Identifier: MIT
import { spawn } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { createReadStream, existsSync, realpathSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { homedir, tmpdir } from 'node:os'
import { delimiter, dirname, join, resolve, isAbsolute } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as sleep } from 'node:timers/promises'

const { env, platform, arch } = process
const win = platform === 'win32'
const exe = win ? 'toa-viewer.exe' : 'toa-viewer'
const cache = join(win ? env.LOCALAPPDATA || homedir() : env.XDG_CACHE_HOME || join(homedir(), '.cache'), 'toa-viewer')
const api = 'https://api.github.com/repos/true-openaccess/toa/releases'
const release = 'https://github.com/true-openaccess/toa/releases'
const token = () => randomBytes(24).toString('hex')
const fail = message => { throw new Error(message) }
const keys = { panel: 'TOA_PANEL_KEY', agent: 'TOA_AGENT_KEY' }

export function compare(a, b) {
  const parts = s => {
    if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(s)) fail('Expected a stable x.y.z version')
    return s.split('.').map(Number)
  }
  const x = parts(a), y = parts(b)
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2]
}

export function checksum(text, name) {
  const hits = text.split(/\r?\n/).map(line => /^([a-fA-F0-9]{64}) [ *](.+)$/.exec(line))
    .filter(m => m && m[2] === name)
  if (hits.length !== 1) fail('Missing or ambiguous release checksum')
  return hits[0][1].toLowerCase()
}

export function childEnv(source, kind, key) {
  const result = { ...source }
  const hosts = [source.NO_PROXY, source.no_proxy, '127.0.0.1,localhost']
    .filter(Boolean).flatMap(s => s.split(',').map(x => x.trim()).filter(Boolean))
  result.NO_PROXY = result.no_proxy = [...new Set(hosts)].join(',')
  for (const k of Object.keys(result)) {
    if (Object.values(keys).includes(k.toUpperCase())) delete result[k]
  }
  if (key) result[keys[kind]] = key
  return result
}

function number(s, max) {
  if (!/^[1-9]\d*$/.test(s) || Number(s) > max) fail('Expected an integer in 1..' + max)
  return Number(s)
}

export function parse(argv) {
  const [action, ...args] = argv
  const allowed = {
    which: '', install: 'tag', push: 'install session-file port lang theme timeout no-browser',
    exec: 'session-file port timeout panel agent arg json', bridge: 'session-file port timeout',
    session: 'session-file port check'
  }
  if (!Object.hasOwn(allowed, action)) fail('Expected which, install, push, bridge, exec or session save')
  const options = allowed[action].split(' ').filter(Boolean)
  const o = {}, pos = [], pairs = []
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]
    if (!arg.startsWith('-')) { pos.push(arg); continue }
    const split = arg.indexOf('=')
    const name = arg.slice(2, split < 0 ? undefined : split)
    if (name === 'key') fail('Use TOA_AGENT_KEY or TOA_PANEL_KEY')
    if (!arg.startsWith('--') || !options.includes(name)) fail('Invalid option for ' + action)
    if (['install', 'no-browser', 'agent', 'panel', 'check'].includes(name)) {
      if (split >= 0) fail('Unexpected value for --' + name)
      o[name] = true
      continue
    }
    const value = split < 0 ? args[++i] : arg.slice(split + 1)
    if (!value || value.startsWith('--')) fail('Missing value for --' + name)
    if (name === 'arg' || name === 'json') {
      const eq = value.indexOf('=')
      if (eq <= 0) fail('Expected KEY=VALUE')
      if (name === 'json') {
        try { JSON.parse(value.slice(eq + 1)) } catch { fail('Invalid JSON argument') }
      }
      pairs.push('--' + name, value)
    } else o[name] = value
  }
  if (o.panel && o.agent) fail('Choose one transport')
  if (pos.length > 1 || (['push','exec'].includes(action) && !pos[0]) ||
      (['which','install'].includes(action) && pos.length)) fail('Unexpected or missing argument')
  if (action === 'session' && (pos[0] !== 'save' || !o['session-file'] || !o.port)) {
    fail('Expected session save --session-file PATH --port P')
  }
  if (o.port !== undefined) o.port = number(o.port, 65535)
  if (o.timeout !== undefined) o.timeout = number(o.timeout, 120)
  if (o.lang !== undefined && !['en','zh'].includes(o.lang)) fail('Expected en or zh')
  if (o.theme !== undefined && !['light','dark'].includes(o.theme)) fail('Expected light or dark')
  return { action, input: pos[0], o, pairs }
}

async function download(url) {
  const r = await fetch(url, { signal: AbortSignal.timeout(120000) })
  if (!r.ok) fail('Release download failed (HTTP ' + r.status + ')')
  return r
}

async function findRelease(tag) {
  if (tag) {
    if (!tag.startsWith('viewer-v') || compare(tag.slice(8), '0.1.2') < 0) fail('Expected viewer-v0.1.2 or newer')
    const r = await (await download(api + '/tags/' + tag)).json()
    if (r.draft || r.prerelease || r.tag_name !== tag) fail('Expected a published stable release')
    return tag
  }
  for (let page = 1; ; page++) {
    const list = await (await download(api + '?per_page=100&page=' + page)).json()
    const hit = list.find(r => !r.draft && !r.prerelease && /^viewer-v\d+\.\d+\.\d+$/.test(r.tag_name)
      && compare(r.tag_name.slice(8), '0.1.2') >= 0)
    if (hit) return hit.tag_name
    if (list.length < 100) fail('No stable Viewer release found')
  }
}

// Replace rather than truncate an existing session, preserving private permissions.
async function replace(file, bytes, mode) {
  await mkdir(dirname(file), { recursive: true, mode: 0o700 })
  const tmp = file + '.' + token()
  try {
    await writeFile(tmp, bytes, { flag: 'wx', mode })
    await rename(tmp, file)
  } finally { await rm(tmp, { force: true }) }
}

async function install(tag) {
  if (platform === 'darwin') {
    const cpu = arch === 'arm64' ? 'arm64' : 'x86_64'
    return { manual: 'Download TOA-Viewer-<VER>-macos-' + cpu + '.dmg and SHA256SUMS.txt from a stable viewer-v* release. Verify with shasum -a 256, mount the image and drag TOA Viewer into Applications.', releases: release }
  }
  if ((!win && platform !== 'linux') || arch !== 'x64') fail('Portable install requires Windows or Linux x64')
  tag = await findRelease(tag)
  const name = 'TOA-Viewer-' + tag.slice(8) + (win ? '-windows-x64.exe' : '-linux-x86_64.AppImage')
  const base = release + '/download/' + tag + '/'
  const digest = checksum(await (await download(base + 'SHA256SUMS.txt')).text(), name)
  const bytes = Buffer.from(await (await download(base + name)).arrayBuffer())
  if (createHash('sha256').update(bytes).digest('hex') !== digest) fail('Checksum mismatch')
  const path = join(cache, exe)
  await replace(path, bytes, 0o700)
  return { path, tag, sha256: digest }
}

function candidates() {
  const standard = win ? env.LOCALAPPDATA && join(env.LOCALAPPDATA, 'TOA Viewer', exe)
    : platform === 'darwin' ? '/Applications/TOA Viewer.app/Contents/MacOS/toa-viewer' : '/usr/bin/toa-viewer'
  return [...new Set([env.TOA_VIEWER, standard, join(cache, exe),
    ...(env.PATH || '').split(delimiter).filter(isAbsolute).map(d => join(d, exe))].filter(Boolean))]
}

// Tests use an interpreter and fixture in place of the native binary.
function start(path, args, options) {
  const [program, ...prefix] = Array.isArray(path) ? path : [path]
  return spawn(program, [...prefix, ...args], options)
}

function capture(path, args, child, timeout) {
  return new Promise((done, reject) => {
    const proc = start(path, args, { env: child, windowsHide: true, stdio: ['ignore','pipe','pipe'],
      // The native push timer starts only after the snapshot has been built.
      timeout: args[0] === '--panel-push' ? 0 : (timeout + 3) * 1000 })
    let out = ''
    proc.stdout.setEncoding('utf8').on('data', chunk => { out += chunk })
    proc.stderr.resume()
    proc.on('error', () => reject(new Error('Cannot start toa-viewer')))
    proc.on('close', code => done({ code, out: out.trim() }))
  })
}

// Older Windows GUI builds treat unknown options as inputs and open a window.
// Look for the bridge flag in native builds before starting a version probe.
async function hasBridge(path) {
  const marker = '--agent-bridge'
  let tail = ''
  for await (const bytes of createReadStream(path, { highWaterMark: 1024 * 1024 })) {
    const chunk = tail + bytes.toString('latin1')
    if (chunk.includes(marker)) return true
    tail = chunk.slice(1 - marker.length)
  }
  return false
}

async function which(allowInstall) {
  for (const path of candidates()) {
    if (!existsSync(path)) continue
    try {
      if (win && !(await hasBridge(path))) continue
      const { code, out } = await capture(resolve(path), ['--version'], childEnv(env), 5)
      const match = /^toa-viewer (\d+\.\d+\.\d+)(?:\s|$)/.exec(out)
      if (code === 0 && match && compare(match[1], '0.1.2') >= 0) return { path: resolve(path), version: match[1] }
    } catch { /* Try the next installed copy. */ }
  }
  if (allowInstall) {
    const result = await install()
    if (result.manual) fail(result.manual)
    return which(false)
  }
  fail('No compatible toa-viewer 0.1.2+ found. Set TOA_VIEWER or ask permission to install.')
}

function connection(kind, port, key) {
  if (!['panel','agent'].includes(kind) || typeof key !== 'string' || !/^[\w-]{8,128}$/.test(key)) {
    fail('Missing or invalid session kind or key')
  }
  port = number(port, 65535)
  const base = 'http://127.0.0.1:' + port
  return { kind, port, key, url: base + (kind === 'panel' ? '/?shell=panel#k=' + key : '') }
}

export async function readSession(file) {
  let data
  try { data = JSON.parse(await readFile(file, 'utf8')) }
  catch (e) {
    if (e.code === 'ENOENT') return null
    fail('Cannot read session file')
  }
  return connection(data.kind, data.port, data.key)
}

export async function saveSession(file, session) {
  const { kind, port, key } = session
  await replace(file, JSON.stringify(connection(kind, port, key)) + '\n', 0o600)
  return { ok: true, kind, port, url: session.url.split('#')[0], sessionFile: file }
}

async function invoke(path, args, kind, key, timeout) {
  const { code, out } = await capture(path, args, childEnv(env, kind, key), timeout)
  let result
  try { result = JSON.parse(out) } catch { fail('Viewer returned no valid JSON. Check the timeout and connection.') }
  if (code !== 0 || !result.ok) process.exitCode = code || 1
  return result
}

function execute(path, session, command, pairs, timeout) {
  const { kind, port, key } = session
  timeout ??= kind === 'panel' ? 15 : 30
  return invoke(path, ['--' + kind + '-exec', '--port', String(port), '--timeout', String(timeout),
    command, ...pairs], kind, key, timeout)
}

async function push(path, file, o, input) {
  const saved = await readSession(file)
  if (saved && saved.kind !== 'panel') fail('Use a separate panel session file')
  const port = o.port ?? saved?.port
  const key = env.TOA_PANEL_KEY ?? saved?.key ?? token()
  const timeout = o.timeout ?? 60
  const args = ['--panel-push', '--timeout', String(timeout)]
  if (port) args.push('--port', String(port))
  if (o.lang) args.push('--lang', o.lang)
  if (o.theme) args.push('--theme', o.theme)
  const reuse = saved && saved.port === port && saved.key === key
  // An explicit port with an environment key also suppresses native auto-open.
  const manual = !reuse && (o['no-browser'] || port)
  const temp = manual && await mkdtemp(join(tmpdir(), 'toa-panel-'))
  try {
    if (manual) {
      const launch = join(temp, 'launch.url.txt')
      args.push('--url-file', launch)
      console.error('Open the private URL from this file as soon as it appears: ' + launch)
    }
    if (o['no-browser'] || reuse) args.push('--no-browser')
    const result = await invoke(path, [...args, resolve(input)], 'panel', key, timeout)
    if (!result.ok || process.exitCode) return result
    const info = await saveSession(file, connection('panel', result.port, key))
    return { ...info, objects: result.objects, rev: result.rev, persisted: result.persisted }
  } finally { if (temp) await rm(temp, { recursive: true, force: true }) }
}

async function bridge(path, file, o, input) {
  const temp = await mkdtemp(join(tmpdir(), 'toa-bridge-'))
  const ready = join(temp, 'connection.json')
  const args = ['--agent-bridge', '--url-file', ready]
  if (o.port) args.push('--port', String(o.port))
  if (input) args.push(resolve(input))
  try {
    const child = start(path, args, { detached: true, stdio: 'ignore', windowsHide: true,
      env: childEnv(env, 'agent', env.TOA_AGENT_KEY) })
    let failed = false
    child.on('error', () => { failed = true })
    child.unref()
    const end = Date.now() + (o.timeout ?? 30) * 1000
    while (Date.now() < end) {
      if (existsSync(ready)) {
        const text = await readFile(ready, 'utf8')
        if (text.trim().endsWith('}')) {
          let data
          try { data = JSON.parse(text) } catch { fail('Invalid bridge announcement') }
          return await saveSession(file, connection('agent', data.port, data.key))
        }
      }
      if (failed || child.exitCode !== null) fail('Desktop exited before connecting')
      await sleep(100)
    }
    fail('Bridge startup timed out. Check the desktop window.')
  } finally { await rm(temp, { recursive: true, force: true }) }
}

export async function main(argv, binary) {
  const { action, o, input, pairs } = parse(argv)
  if (action === 'install') return install(o.tag)
  const file = resolve(o['session-file'] ?? join(cache, 'session.json'))
  if (action === 'session') {
    const s = connection('agent', o.port, env.TOA_AGENT_KEY)
    if (o.check) {
      const result = await execute(binary ?? (await which()).path, s, 'health', [])
      if (!result.ok || process.exitCode) return result
    }
    return saveSession(file, s)
  }
  const found = binary ? { path: binary } : await which(o.install)
  if (action === 'which') return found
  if (action === 'push') return push(found.path, file, o, input)
  if (action === 'bridge') return bridge(found.path, file, o, input)
  const stored = await readSession(file)
  const kind = o.panel ? 'panel' : o.agent ? 'agent' : stored?.kind
  if (!kind) fail('Choose --panel or --agent and supply a port and environment key')
  const saved = stored?.kind === kind ? stored : null
  const port = o.port ?? saved?.port
  const key = env[keys[kind]] ?? (port === saved?.port ? saved?.key : undefined)
  return execute(found.path, connection(kind, port, key), input, pairs, o.timeout)
}

// Node can resolve a linked module URL while leaving argv[1] under the link.
function entryPath(path) {
  let actual
  try { actual = realpathSync.native(path) }
  catch { actual = resolve(path) }
  return win ? actual.toLowerCase() : actual
}

if (process.argv[1] && entryPath(process.argv[1]) === entryPath(fileURLToPath(import.meta.url))) {
  try { console.log(JSON.stringify(await main(process.argv.slice(2)))) }
  catch (e) {
    console.error(JSON.stringify({ ok: false, error: e.message }))
    process.exitCode = 1
  }
}
