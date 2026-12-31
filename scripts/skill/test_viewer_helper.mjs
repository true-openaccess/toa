// SPDX-License-Identifier: MIT
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import assert from 'node:assert/strict'
import { mkdtemp, readFile, rm, stat, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { childEnv, checksum, compare, main, parse, readSession, saveSession } from '../../skills/toa/scripts/viewer.mjs'

test('parse typed arguments in order and reject ambiguous or unsafe input', () => {
  const cmd = parse(['exec','select','--arg','id=a=b','--json','clear=false','--port','1234'])
  assert.deepEqual(cmd.pairs, ['--arg','id=a=b','--json','clear=false'])
  assert.equal(cmd.o.port, 1234)
  for (const input of ['exec state --port 0','exec state --port 65536','push --theme red input',
    'exec state --timeout 121','exec state --json a=x','exec state --key=secret',
    'exec state --panel --agent','session save --port 1234','bridge --key secret']) {
    assert.throws(() => parse(input.split(' ')))
  }
})

test('merge proxy exclusions and scope environment keys', () => {
  const env = childEnv({ NO_PROXY: 'private,localhost', no_proxy: 'private,other', TOA_AGENT_KEY: 'old' }, 'panel','new')
  assert.equal(env.NO_PROXY, 'private,localhost,other,127.0.0.1')
  assert.equal(env.no_proxy, env.NO_PROXY)
  assert.equal(env.TOA_PANEL_KEY, 'new')
  assert.equal(env.TOA_AGENT_KEY, undefined)
})

test('stable versions and exact checksum names', () => {
  assert.ok(compare('0.1.10','0.1.2') > 0)
  assert.ok(compare('0.1.1','0.1.2') < 0)
  assert.equal(compare('0.1.2','0.1.2'), 0)
  assert.throws(() => compare('0.1.2-rc.1','0.1.2'))
  const sha = 'ab'.repeat(32)
  assert.equal(checksum(sha+'  package.exe\r\n','package.exe'), sha)
  assert.equal(checksum(sha+' *package.exe','package.exe'), sha)
  assert.throws(() => checksum(sha+'  xpackage.exe','package.exe'))
  assert.throws(() => checksum((sha+'  package.exe\n').repeat(2),'package.exe'))
})

async function scratch(t) {
  const root = await mkdtemp(join(tmpdir(), 'toa-helper-'))
  t.after(() => rm(root, { recursive:true, force:true }))
  return root
}

test('a linked skill runs the helper directly but stays silent on import', async t => {
  const root = await scratch(t)
  const link = join(root, 'linked skill')
  const source = fileURLToPath(new URL('../../skills/toa/', import.meta.url))
  await symlink(source, link, process.platform === 'win32' ? 'junction' : 'dir')
  const script = join(link, 'scripts', 'viewer.mjs')
  const file = join(root, 'session.json')
  const options = { encoding: 'utf8', env: { ...process.env, TOA_AGENT_KEY: 'offline-test' } }
  const output = execFileSync(process.execPath, [
    script, 'session', 'save', '--session-file', file, '--port', '4567'
  ], options)
  const result = JSON.parse(output)
  assert.equal(result.ok, true)
  assert.equal(result.port, 4567)
  assert.equal((await readSession(file)).kind, 'agent')
  assert.equal(execFileSync(process.execPath, [
    '--input-type=module', '-e', "import { pathToFileURL } from 'node:url'; await import(pathToFileURL(process.argv[2]))",
    "importer.mjs", script
  ], options), '')
})

test('private session round trip and replacement', async t => {
  const file = join(await scratch(t),'session.json')
  assert.equal(await readSession(file), null)
  const s = {kind:'panel',port:4444,key:'abcdefgh',url:'http://127.0.0.1:4444/?shell=panel#k=abcdefgh'}
  for (let i=0; i<2; i++) {
    const info = await saveSession(file,s)
    assert.ok(!JSON.stringify(info).includes(s.key))
    assert.deepEqual(await readSession(file),s)
    if (process.platform !== 'win32') assert.equal((await stat(file)).mode & 0o777,0o600)
  }
  await writeFile(file,'{}')
  await assert.rejects(readSession(file))
})

test('native argument forwarding, panel reuse, bridge startup and manual health', async t => {
  const root = await scratch(t)
  const mock = join(root,'mock viewer.mjs')
  const file = join(root,'private.json')
  const log = join(root,'log')
  const vars = ['TOA_AGENT_KEY','TOA_PANEL_KEY']
  for (const k of vars) {
    const original = process.env[k]
    t.after(() => { if (original === undefined) delete process.env[k]; else process.env[k] = original })
    delete process.env[k]
  }
  await writeFile(mock, `
import { appendFileSync,writeFileSync } from 'node:fs'
const args = process.argv.slice(2)
const panel = args[0].startsWith('--panel')
const key = panel ? process.env.TOA_PANEL_KEY : process.env.TOA_AGENT_KEY
appendFileSync(${JSON.stringify(log)}, JSON.stringify({args, hasKey:!!key, proxy:process.env.NO_PROXY})+'\\n')
const file = args.indexOf('--url-file')
if (file >= 0) writeFileSync(args[file+1], panel ? 'private' : JSON.stringify({port:4567,key:'mock-secret'}))
console.log(JSON.stringify({ok:true,port:4321,rev:1}))
`)
  const run = async (...args) => {
    const result = await main([...args,'--session-file',file],[process.execPath,mock])
    assert.equal(result.ok,true)
    assert.ok(!JSON.stringify(result).includes((await readSession(file)).key))
  }
  await run('push','--no-browser','--lang','en',root)
  await run('push',root)
  await run('exec','set-view','--json','sidebar=true')
  await run('bridge',root)
  await run('exec','open','--arg','path='+root)
  process.env.TOA_AGENT_KEY='manual-key'
  await run('session','save','--port','9999','--check')
  assert.equal((await readSession(file)).port,9999)
  const rows=(await readFile(log,'utf8')).trim().split('\n').map(line=>JSON.parse(line))
  assert.equal(rows.length,6)
  assert.ok(rows.every(r=>!r.args.includes('--key') && r.proxy.includes('127.0.0.1')))
  assert.ok(rows[0].args.includes('--url-file'))
  assert.ok(rows[1].args.includes('4321') && rows[1].hasKey)
  assert.deepEqual(rows[2].args,['--panel-exec','--port','4321','--timeout','15','set-view','--json','sidebar=true'])
  assert.ok(rows[3].args.includes('--agent-bridge'))
  assert.ok(rows[4].args.includes('--agent-exec') && rows[4].args.includes('4567') && rows[4].hasKey)
  assert.ok(rows[5].args.includes('health') && rows[5].hasKey)
})
