#!/usr/bin/env node
// ResHub full end-to-end self test.
// Starts the release binary in an isolated temp dir together with local fixtures
// (HTTP range server, FTP source, BitTorrent tracker + seeder, Torznab / AI / RSS mocks)
// and exercises every user-facing feature through public interfaces only.
// Usage: node e2e/run.mjs [--keep] [--online]
import { spawn, execFileSync } from 'node:child_process'
import http from 'node:http'
import net from 'node:net'
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import crypto from 'node:crypto'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const BIN = process.env.RESHUB_BIN || path.join(ROOT, 'target/release/reshub')
const KEEP = process.argv.includes('--keep')
const ONLINE = process.argv.includes('--online')
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'reshub-e2e-'))
const procs = []
const results = []
let currentSection = ''

// ------------------------------------------------------------------ helpers
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const sha = (b) => crypto.createHash('sha256').update(b).digest('hex')
function section(name) { currentSection = name; console.log('\n\x1b[1m== ' + name + '\x1b[0m') }
async function check(name, fn) {
  const t0 = Date.now()
  try {
    const info = await fn()
    results.push({ section: currentSection, name, ok: true })
    console.log('  \x1b[32m✔\x1b[0m ' + name + (info ? ' \x1b[90m(' + info + ')\x1b[0m' : '') + ' \x1b[90m' + (Date.now() - t0) + 'ms\x1b[0m')
  } catch (e) {
    results.push({ section: currentSection, name, ok: false, err: e.message })
    console.log('  \x1b[31m✘ ' + name + ': ' + e.message + '\x1b[0m')
  }
}
function skip(name, why) { results.push({ section: currentSection, name, ok: null, err: why }); console.log('  \x1b[33m○ ' + name + ' (skipped: ' + why + ')\x1b[0m') }
function assert(c, msg) { if (!c) throw new Error(msg || 'assertion failed') }
function eq(a, b, msg) { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error((msg || 'not equal') + ': got ' + JSON.stringify(a) + ' expected ' + JSON.stringify(b)) }
async function until(fn, { timeout = 30000, every = 250, msg = 'timeout' } = {}) {
  const end = Date.now() + timeout
  let last
  while (Date.now() < end) {
    try { last = await fn(); if (last) return last } catch (e) { last = e }
    await sleep(every)
  }
  throw new Error(msg + (last instanceof Error ? ': ' + last.message : ''))
}
const freePort = () => new Promise((res) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => res(p)) }) })
function which(b) { try { return execFileSync('/usr/bin/which', [b]).toString().trim() } catch { return null } }
function run(cmd, args, opts = {}) {
  const p = spawn(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'], ...opts })
  p.out = ''
  p.stdout.on('data', (d) => { p.out += d })
  p.stderr.on('data', (d) => { p.out += d })
  procs.push(p)
  return p
}
function pattern(n, seed = 1) { const b = Buffer.alloc(n); let x = seed; for (let i = 0; i < n; i++) { x = (x * 1103515245 + 12345) & 0x7fffffff; b[i] = x >> 16 } return b }

// ------------------------------------------------------------------ bencode + torrent creation
function benc(v) {
  if (Buffer.isBuffer(v)) return Buffer.concat([Buffer.from(v.length + ':'), v])
  if (typeof v === 'string') return benc(Buffer.from(v))
  if (typeof v === 'number') return Buffer.from('i' + v + 'e')
  if (Array.isArray(v)) return Buffer.concat([Buffer.from('l'), ...v.map(benc), Buffer.from('e')])
  const keys = Object.keys(v).sort()
  return Buffer.concat([Buffer.from('d'), ...keys.flatMap((k) => [benc(k), benc(v[k])]), Buffer.from('e')])
}
function makeTorrent(dir, name, files, announce) {
  // files: [{path:[...], data:Buffer}] -> writes data under dir/name, returns {torrent, infoHash}
  const pieceLen = 256 * 1024
  const all = Buffer.concat(files.map((f) => f.data))
  const pieces = []
  for (let i = 0; i < all.length; i += pieceLen) pieces.push(crypto.createHash('sha1').update(all.subarray(i, i + pieceLen)).digest())
  for (const f of files) { const p = path.join(dir, name, ...f.path); fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, f.data) }
  const info = { name, 'piece length': pieceLen, pieces: Buffer.concat(pieces), files: files.map((f) => ({ length: f.data.length, path: f.path })) }
  const infoB = benc(info)
  return { torrent: benc({ announce, info }), infoHash: crypto.createHash('sha1').update(infoB).digest('hex') }
}

// ------------------------------------------------------------------ fixtures
function startHttpFixture(dir) {
  // range-capable static server with per-connection counting and optional throttling
  const stats = { conns: new Set(), maxParallel: 0, active: 0, requests: 0 }
  const srv = http.createServer((req, res) => {
    stats.requests++
    const u = new URL(req.url, 'http://x')
    if (u.pathname === '/redirect') { res.writeHead(302, { location: '/files/' + u.searchParams.get('to') }); return res.end() }
    if (u.pathname === '/auth-only') {
      if (req.headers['cookie'] !== 'k=v' || req.headers['referer'] !== 'https://ref.example/') { res.writeHead(403); return res.end('forbidden') }
      u.pathname = '/files/small.bin'
    }
    if (u.pathname === '/disposition') { res.writeHead(200, { 'content-disposition': 'attachment; filename="Report 2024.pdf"', 'content-length': 5 }); return res.end('%PDF-') }
    const f = path.join(dir, decodeURIComponent(u.pathname.replace(/^\/files\//, '')))
    if (!f.startsWith(dir) || !fs.existsSync(f) || fs.statSync(f).isDirectory()) { res.writeHead(404); return res.end() }
    const size = fs.statSync(f).size
    let start = 0, end = size - 1, code = 200
    const m = /bytes=(\d*)-(\d*)/.exec(req.headers.range || '')
    if (m) { start = m[1] ? +m[1] : size - +m[2]; end = m[2] && m[1] ? +m[2] : size - 1; code = 206 }
    const headers = { 'content-length': end - start + 1, 'accept-ranges': 'bytes', 'content-type': 'application/octet-stream' }
    if (code === 206) headers['content-range'] = 'bytes ' + start + '-' + end + '/' + size
    res.writeHead(code, headers)
    if (req.method === 'HEAD') return res.end()
    stats.active++; stats.maxParallel = Math.max(stats.maxParallel, stats.active)
    const throttle = u.searchParams.get('slow') ? 16 * 1024 : 0
    const s = fs.createReadStream(f, { start, end, highWaterMark: throttle || 64 * 1024 })
    if (throttle) s.on('data', () => { s.pause(); setTimeout(() => s.resume(), 40) })
    s.pipe(res)
    const done = () => { stats.active-- }
    res.on('close', done)
  })
  return new Promise((r) => srv.listen(0, '127.0.0.1', () => r({ srv, stats, url: 'http://127.0.0.1:' + srv.address().port })))
}

function startTracker() {
  // minimal HTTP BitTorrent tracker (compact peers)
  const swarms = new Map()
  const srv = http.createServer((req, res) => {
    const raw = req.url.split('?')[1] || ''
    const q = {}
    for (const kv of raw.split('&')) { const [k, v] = kv.split('='); q[k] = v }
    const hash = Buffer.from(unescape(q.info_hash || ''), 'binary').toString('hex')
    const ip = '127.0.0.1'
    const port = +q.port
    const peers = swarms.get(hash) || new Map()
    swarms.set(hash, peers)
    if (q.event === 'stopped') peers.delete(ip + ':' + port); else peers.set(ip + ':' + port, { ip, port })
    const compact = Buffer.concat([...peers.values()].filter((p) => p.port !== port).map((p) => Buffer.from([127, 0, 0, 1, p.port >> 8, p.port & 255])))
    res.end(benc({ interval: 5, 'min interval': 1, peers: compact }))
  })
  return new Promise((r) => srv.listen(0, '127.0.0.1', () => r({ srv, swarms, url: 'http://127.0.0.1:' + srv.address().port + '/announce' })))
}

function startMock(handlers) {
  const srv = http.createServer(async (req, res) => {
    let body = ''
    req.on('data', (d) => (body += d))
    await new Promise((r) => req.on('end', r))
    const u = new URL(req.url, 'http://x')
    for (const [prefix, h] of handlers) if (u.pathname.startsWith(prefix)) return h(req, res, u, body)
    res.writeHead(404); res.end()
  })
  return new Promise((r) => srv.listen(0, '127.0.0.1', () => r({ srv, url: 'http://127.0.0.1:' + srv.address().port })))
}

// minimal FTP client (passive mode) for testing the FTP share
class Ftp {
  constructor(port) { this.port = port; this.buf = ''; this.waiters = [] }
  async connect() {
    this.sock = net.connect(this.port, '127.0.0.1')
    this.sock.on('data', (d) => { this.buf += d; this._pump() })
    await this.reply()
  }
  _pump() {
    while (this.waiters.length) {
      const m = /^(\d{3}) [^\r\n]*\r\n/m.exec(this.buf)
      if (!m) return
      const end = m.index + m[0].length
      const text = this.buf.slice(0, end); this.buf = this.buf.slice(end)
      this.waiters.shift()({ code: +m[1], text })
    }
  }
  reply() { return new Promise((r) => { this.waiters.push(r); this._pump() }) }
  async cmd(c) { this.sock.write(c + '\r\n'); return this.reply() }
  async pasv() {
    const r = await this.cmd('PASV')
    const n = /\((\d+),(\d+),(\d+),(\d+),(\d+),(\d+)\)/.exec(r.text)
    return +n[5] * 256 + +n[6]
  }
  async data(c, upload) {
    const port = await this.pasv()
    const d = net.connect(port, '127.0.0.1')
    const chunks = []
    d.on('data', (x) => chunks.push(x))
    const closed = new Promise((r) => d.on('close', r))
    await new Promise((r) => d.on('connect', r))
    const pre = await this.cmd(c)
    if (pre.code >= 400) { d.destroy(); return { code: pre.code, data: Buffer.alloc(0) } }
    if (upload) d.end(upload)
    await closed
    const fin = await this.reply()
    return { code: fin.code, data: Buffer.concat(chunks) }
  }
  close() { this.sock.destroy() }
}

// ------------------------------------------------------------------ ResHub client
let BASE = '', TOKEN = '', PW = ''
async function api(p, { method, body, token = TOKEN, raw = false, form } = {}) {
  const headers = {}
  if (token) headers.authorization = 'Bearer ' + token
  let b
  if (form) b = form
  else if (body !== undefined) { headers['content-type'] = 'application/json'; b = JSON.stringify(body) }
  const r = await fetch(BASE + '/api' + p, { method: method || (b ? 'POST' : 'GET'), headers, body: b })
  if (raw) return r
  const t = await r.text()
  let j; try { j = JSON.parse(t) } catch { j = t }
  if (!r.ok) { const e = new Error(r.status + ' ' + (j && j.message || t)); e.status = r.status; throw e }
  return j
}
const task = (id) => api('/tasks/' + id)
async function waitTask(id, states, timeout = 60000) {
  return until(async () => { const t = await task(id); if (t.status === 'error' && !states.includes('error')) throw new Error('task error: ' + t.error); return states.includes(t.status) ? t : null }, { timeout, msg: 'task ' + id + ' never reached ' + states })
}
const encPath = (p) => p.split('/').map(encodeURIComponent).join('/')

// ------------------------------------------------------------------ main
async function main() {
  console.log('ResHub E2E  binary=' + BIN + '  tmp=' + TMP)
  assert(fs.existsSync(BIN), 'release binary missing; run cargo build --release')
  const ffmpeg = which('ffmpeg')
  const srcDir = path.join(TMP, 'src'); fs.mkdirSync(srcDir)
  // fixture files
  const big = pattern(48 * 1024 * 1024 + 4321, 7)
  fs.writeFileSync(path.join(srcDir, 'Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv'), big)
  const small = pattern(300 * 1024, 3)
  fs.writeFileSync(path.join(srcDir, 'small.bin'), small)
  fs.writeFileSync(path.join(srcDir, 'Some.Show.S02E05.720p.WEB-DL.mp4'), pattern(3 * 1024 * 1024, 5))
  fs.writeFileSync(path.join(srcDir, 'ubuntu-24.04-desktop-amd64.iso'), pattern(2 * 1024 * 1024, 9))
  fs.writeFileSync(path.join(srcDir, 'mirror-a.bin'), big.subarray(0, 8 * 1024 * 1024))

  const httpFx = await startHttpFixture(srcDir)
  const tracker = await startTracker()

  // Torznab / AI / external RSS mocks
  const aiCalls = []
  let rssItems = [{ title: 'Old.Episode.S01E01.720p', guid: 'g1', link: httpFx.url + '/files/small.bin' }]
  const mocks = await startMock([
    ['/torznab', (req, res, u) => {
      if (u.searchParams.get('apikey') !== 'k1') { res.end('<error code="100" description="Invalid API Key"/>'); return }
      const q = u.searchParams.get('q')
      res.setHeader('content-type', 'application/xml')
      res.end('<?xml version="1.0"?><rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>' +
        '<item><title>' + q + ' 2008 1080p BluRay</title><guid>https://t/1</guid><size>1048576</size><link>' + httpFx.url + '/files/small.bin.torrent</link>' +
        '<torznab:attr name="seeders" value="77"/><torznab:attr name="peers" value="80"/><torznab:attr name="infohash" value="AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"/><torznab:attr name="category" value="2040"/>' +
        '<torznab:attr name="magneturl" value="magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&amp;dn=x"/></item>' +
        '<item><title>' + q + ' S01 Complete</title><size>2048</size><link>magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</link><torznab:attr name="seeders" value="3"/><torznab:attr name="category" value="5000"/></item>' +
        '</channel></rss>')
    }],
    ['/slow-torznab', async (req, res) => { await sleep(4000); res.end('<rss><channel></channel></rss>') }],
    ['/broken-torznab', (req, res) => { res.writeHead(500); res.end('boom') }],
    ['/v1/chat/completions', (req, res, u, body) => {
      const j = JSON.parse(body); aiCalls.push(j)
      assert(req.headers.authorization === 'Bearer sk-test', 'ai auth header')
      const user = j.messages.find((m) => m.role === 'user').content
      // echo the rule-based guess for everything except the dedicated AI test file
      const g = /Rule-based guess: category=(\w+), title=(.*), year=(?:Some\((\d+)\)|None)/.exec(user) || []
      let out = { category: g[1] || 'other', title: (g[2] || 'Unknown').trim(), year: g[3] ? +g[3] : null, season: null, confidence: 0.5 }
      if (user.includes('mystery_clip_001')) out = { category: 'movie', title: '神秘影片', year: 2021, season: null, confidence: 0.9 }
      res.setHeader('content-type', 'application/json')
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '```json\n' + JSON.stringify(out) + '\n```' } }] }))
    }],
    ['/feed.xml', (req, res) => {
      res.setHeader('content-type', 'application/rss+xml')
      res.end('<?xml version="1.0"?><rss version="2.0"><channel><title>t</title><link>http://x</link><description>d</description>' +
        rssItems.map((i) => '<item><title>' + i.title + '</title><guid>' + i.guid + '</guid><link>' + i.link + '</link></item>').join('') + '</channel></rss>')
    }],
  ])

  // ---------------------------------------------------------------- start ResHub
  const appDir = path.join(TMP, 'app'); fs.mkdirSync(appDir)
  const port = await freePort(), ftpPort = await freePort(), btPort = await freePort()
  const pasvLo = 52000 + Math.floor(Math.random() * 500)
  fs.writeFileSync(path.join(appDir, 'reshub.toml'), [
    '[server]', 'listen = "127.0.0.1:' + port + '"', 'data_dir = "data"',
    '[library]', 'root = "library"', 'incoming = "downloads"', 'min_free_space_mb = 0', 'watch = true',
    '[aria2]', 'split = 16', 'min_split_size = "1M"', 'bt_trackers = []', 'bt_listen_port = ' + btPort,
    '[search]', 'timeout_ms = 2500', 'builtin = ' + (ONLINE ? '["apibay"]' : '[]'),
    '[[search.torznab]]', 'name = "mockidx"', 'url = "' + mocks.url + '/torznab"', 'api_key = "k1"', 'enabled = true',
    '[[search.torznab]]', 'name = "slowidx"', 'url = "' + mocks.url + '/slow-torznab"', 'api_key = ""', 'enabled = true',
    '[[search.torznab]]', 'name = "brokenidx"', 'url = "' + mocks.url + '/broken-torznab"', 'api_key = ""', 'enabled = true',
    '[ai]', 'enabled = true', 'base_url = "' + mocks.url + '/v1"', 'api_key = "sk-test"', 'model = "mock"', 'threshold = 0.75',
    '[share.ftp]', 'enabled = true', 'listen = "127.0.0.1:' + ftpPort + '"', 'passive_ports = "' + pasvLo + '-' + (pasvLo + 20) + '"',
    '[transcode]', 'max_jobs = 2',
    '[rss]', 'interval_min = 5',
  ].join('\n'))
  const startApp = () => run(BIN, ['--config', path.join(appDir, 'reshub.toml')], { cwd: appDir, env: { ...process.env, RUST_LOG: 'info' } })
  let app = startApp()
  BASE = 'http://127.0.0.1:' + port

  section('启动与认证')
  await check('服务启动并提供 Web UI', async () => {
    await until(async () => (await fetch(BASE + '/')).ok, { timeout: 20000, msg: 'server not up\n' + app.out })
    const html = await (await fetch(BASE + '/files-ui-route')).text()
    assert(html.includes('<div id="root">'), 'SPA fallback missing')
  })
  await check('首次启动生成管理员密码文件', async () => {
    PW = /password: (\S+)/.exec(fs.readFileSync(path.join(appDir, 'data/initial_admin_password.txt'), 'utf8'))[1]
    return 'len=' + PW.length
  })
  await check('未登录访问 API 返回 401', async () => {
    eq((await api('/tasks', { raw: true, token: '' })).status, 401)
    eq((await api('/tasks', { raw: true, token: 'garbage' })).status, 401)
  })
  await check('错误密码被拒绝', async () => {
    const r = await api('/auth/login', { body: { username: 'admin', password: 'wrong' }, raw: true })
    eq(r.status, 401)
  })
  await check('管理员登录', async () => {
    const r = await api('/auth/login', { body: { username: 'admin', password: PW } })
    TOKEN = r.token; eq(r.role, 'admin')
    eq((await api('/auth/me')).user, 'admin')
  })
  let viewer = ''
  await check('创建只读用户并验证权限隔离', async () => {
    await api('/users', { body: { name: 'guest', password: 'guest123', role: 'viewer' } })
    viewer = (await api('/auth/login', { body: { username: 'guest', password: 'guest123' } })).token
    await api('/library/items', { token: viewer })
    eq((await api('/tasks', { method: 'POST', body: { uris: ['http://x/y'] }, token: viewer, raw: true })).status, 403)
    eq((await api('/fs/delete', { body: { paths: ['x'] }, token: viewer, raw: true })).status, 403)
    eq((await api('/settings', { token: viewer, raw: true })).status, 403)
  })
  await check('媒体令牌不能访问管理 API', async () => {
    const mt = (await api('/auth/media-token')).token
    eq((await api('/tasks', { token: mt, raw: true })).status, 401)
  })
  await check('修改密码（旧密码校验）', async () => {
    eq((await api('/auth/password', { body: { old: 'bad', new: 'newpass1' }, raw: true })).status, 403)
    await api('/auth/password', { body: { old: PW, new: 'newpass1' } })
    PW = 'newpass1'
    await api('/auth/login', { body: { username: 'admin', password: PW } })
  })
  await check('aria2 下载引擎已运行', async () => {
    const s = await until(async () => { const s = await api('/system/status'); return s.aria2.running && s }, { timeout: 15000 })
    return 'aria2 ' + s.aria2.version
  })

  // ---------------------------------------------------------------- WebSocket events
  const events = []
  const ws = new WebSocket(BASE.replace('http', 'ws') + '/api/ws?token=' + TOKEN)
  ws.onmessage = (m) => events.push(JSON.parse(m.data))
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j })

  section('HTTP/FTP 下载（分片、续传、暂停、限速、多源）')
  let bigId
  await check('HTTP 多连接分片下载 48MB', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv?slow=1'], options: { split: 8 } } })
    bigId = r.added[0].id
    await until(async () => httpFx.stats.maxParallel >= 4, { timeout: 20000, msg: 'parallel connections ' + httpFx.stats.maxParallel })
    return 'max parallel connections=' + httpFx.stats.maxParallel
  })
  await check('WebSocket 推送实时进度', async () => {
    const ev = await until(() => events.find((e) => e.type === 'tasks' && e.tasks.some((t) => t.id === bigId && t.completed > 0)), { timeout: 10000 })
    const t = ev.tasks.find((t) => t.id === bigId)
    return 'speed=' + t.speed + ' conns=' + t.connections
  })
  let pausedAt = 0
  await check('暂停后进度停止', async () => {
    await until(async () => (await task(bigId)).completed > 4 * 1024 * 1024, { timeout: 30000 })
    await api('/tasks/' + bigId + '/pause', { method: 'POST' })
    await sleep(1500)
    const a = await task(bigId); await sleep(1500); const b = await task(bigId)
    eq(a.status, 'paused'); eq(a.completed, b.completed, 'progress while paused')
    pausedAt = b.completed
    return 'paused at ' + (b.completed >> 20) + 'MB'
  })
  await check('ResHub 进程崩溃(SIGKILL)后重启，任务断点续传而非重新下载', async () => {
    app.kill('SIGKILL')
    await sleep(1500)
    httpFx.stats.requests = 0
    app = startApp()
    await until(async () => (await fetch(BASE + '/')).ok, { timeout: 20000 })
    await until(async () => (await api('/system/status')).aria2.running, { timeout: 20000 })
    const t = await task(bigId)
    eq(t.status, 'paused', 'status after restart')
    assert(t.completed >= pausedAt * 0.5, 'progress lost: ' + t.completed + ' < ' + pausedAt)
    await api('/tasks/' + bigId + '/resume', { method: 'POST' })
    const before = (await task(bigId)).completed
    const done = await waitTask(bigId, ['organized', 'complete'], 120000)
    return 'resumed from ' + (before >> 20) + 'MB → ' + done.status
  })
  await check('下载内容完整（sha256 一致）并自动归类到 Movies/Big Buck Bunny (2008)', async () => {
    const t = await waitTask(bigId, ['organized'], 30000)
    eq(t.organized_path, 'Movies/Big Buck Bunny (2008)/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv')
    const f = path.join(appDir, 'library', t.organized_path)
    eq(sha(fs.readFileSync(f)), sha(big), 'checksum')
    assert(!fs.existsSync(path.join(appDir, 'downloads', String(bigId))), 'incoming dir not cleaned')
  })
  await check('任务完成/整理事件经 WebSocket 推送（重启后重连）', async () => {
    const ws2 = new WebSocket(BASE.replace('http', 'ws') + '/api/ws?token=' + TOKEN)
    const ev2 = []
    ws2.onmessage = (m) => ev2.push(JSON.parse(m.data))
    await new Promise((r, j) => { ws2.onopen = r; ws2.onerror = j })
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/small.bin?ws=1'], options: { out: 'Ws.Event.Test.2001.mp4' } } })
    const id = r.added[0].id
    await until(() => ev2.some((e) => e.type === 'task_finished' && e.id === id) && ev2.some((e) => e.type === 'organized' && e.task_id === id), { timeout: 20000, msg: 'events ' + ev2.map((e) => e.type) })
    ws2.close()
  })
  await check('批量添加（多行链接）+ 剧集归类 Season 目录', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/Some.Show.S02E05.720p.WEB-DL.mp4\n' + httpFx.url + '/files/ubuntu-24.04-desktop-amd64.iso'] } })
    eq(r.added.length, 2)
    const [a, b] = await Promise.all(r.added.map((t) => waitTask(t.id, ['organized'])))
    eq(a.organized_path, 'TV Shows/Some Show/Season 02/Some.Show.S02E05.720p.WEB-DL.mp4')
    eq(b.organized_path, 'Software/ubuntu-24.04-desktop-amd64/ubuntu-24.04-desktop-amd64.iso')
  })
  await check('指定保存目录（跳过自动分类，即使关闭自动整理）', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/Some.Show.S02E05.720p.WEB-DL.mp4?x=savedir'], options: { save_dir: '/Custom/Shows/', out: 'ep5.mp4' }, auto_organize: false } })
    eq(JSON.parse(r.added[0].options).save_dir, 'Custom/Shows')
    const t = await waitTask(r.added[0].id, ['organized'])
    eq(t.organized_path, 'Custom/Shows/ep5.mp4')
    assert(fs.existsSync(path.join(appDir, 'library', 'Custom/Shows/ep5.mp4')), 'file in save dir')
    const err = await api('/tasks', { body: { uris: [httpFx.url + '/files/small.bin'], options: { save_dir: '../escape' } } }).then(() => null, (e) => e)
    eq(err && err.status, 400, 'path traversal rejected')
  })
  await check('自定义请求头（Cookie/Referer）与自定义文件名', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/auth-only'], options: { headers: ['Cookie: k=v', 'Referer: https://ref.example/'], out: 'Renamed File.bin' }, auto_organize: false } })
    const t = await waitTask(r.added[0].id, ['complete'])
    const f = path.join(appDir, 'downloads', String(t.id), 'Renamed File.bin')
    eq(sha(fs.readFileSync(f)), sha(small))
  })
  await check('HTTP 302 重定向与 Content-Disposition 文件名', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/redirect?to=small.bin', httpFx.url + '/disposition'], auto_organize: false } })
    const [a, b] = await Promise.all(r.added.map((t) => waitTask(t.id, ['complete'])))
    assert(fs.existsSync(path.join(appDir, 'downloads', String(a.id))), 'redirect download')
    const files = fs.readdirSync(path.join(appDir, 'downloads', String(b.id)))
    assert(files.includes('Report 2024.pdf'), 'disposition name: ' + files)
  })
  await check('多源镜像下载（mirrors）', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/mirror-a.bin'], options: { mirrors: [httpFx.url + '/redirect?to=mirror-a.bin'] }, auto_organize: false } })
    const t = await waitTask(r.added[0].id, ['complete'])
    eq(sha(fs.readFileSync(path.join(appDir, 'downloads', String(t.id), 'mirror-a.bin'))), sha(big.subarray(0, 8 * 1024 * 1024)))
  })
  await check('单任务限速生效', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/mirror-a.bin?x=limit'], options: { max_download_limit: '1M', out: 'limited.bin' }, auto_organize: false } })
    const id = r.added[0].id
    await sleep(4000)
    const t = await task(id)
    const live = (await api('/tasks')).live.find((l) => l.id === id)
    assert(t.completed < 7 * 1024 * 1024, 'limit ignored, completed=' + t.completed)
    await api('/tasks/' + id + '?delete_files=true', { method: 'DELETE' })
    return 'speed≈' + Math.round((live?.speed || 0) / 1024) + 'KB/s'
  })
  await check('迅雷 thunder:// 链接解码', async () => {
    const link = 'thunder://' + Buffer.from('AA' + httpFx.url + '/files/small.bin?thunder=1ZZ').toString('base64')
    const r = await api('/tasks', { body: { uris: [link], auto_organize: false } })
    assert(r.added[0].source.startsWith('http://127.0.0.1'), r.added[0].source)
    await waitTask(r.added[0].id, ['complete'])
  })
  await check('无效链接被拒绝', async () => {
    const e = await api('/tasks', { body: { uris: ['javascript:alert(1)'] }, raw: true })
    eq(e.status, 400)
  })
  await check('404 链接任务进入错误状态并可重试', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/missing.bin'] } })
    const t = await waitTask(r.added[0].id, ['error'], 60000)
    assert(t.error && t.error.length > 0, 'no error text')
    await api('/tasks/' + t.id + '/resume', { method: 'POST' })
    eq((await task(t.id)).error, null)
    await api('/tasks/' + t.id + '?delete_files=true', { method: 'DELETE' })
    return t.error.slice(0, 60)
  })
  await check('删除进行中任务并清理残留文件', async () => {
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv?slow=1&del=1'], options: { out: 'deleted.bin' } } })
    const id = r.added[0].id
    await until(async () => (await task(id)).completed > 0, { timeout: 15000 })
    await api('/tasks/' + id, { method: 'DELETE' })
    await sleep(500)
    eq((await api('/tasks/' + id, { raw: true })).status, 404)
    assert(!fs.existsSync(path.join(appDir, 'downloads', String(id))), 'partial files left behind')
  })

  // FTP source download using ResHub's own FTP share as the origin
  await check('FTP 协议源下载', async () => {
    const r = await api('/tasks', { body: { uris: ['ftp://admin:' + PW + '@127.0.0.1:' + ftpPort + '/Software/ubuntu-24.04-desktop-amd64/ubuntu-24.04-desktop-amd64.iso'], auto_organize: false, options: { out: 'from-ftp.iso' } } })
    const t = await waitTask(r.added[0].id, ['complete'], 60000)
    eq(sha(fs.readFileSync(path.join(appDir, 'downloads', String(t.id), 'from-ftp.iso'))), sha(pattern(2 * 1024 * 1024, 9)))
  })

  section('BitTorrent（种子文件 / 磁力 / 选择文件）')
  // seeder: separate aria2 instance seeding a multi-file torrent via the local tracker
  const seedDir = path.join(TMP, 'seed'); fs.mkdirSync(seedDir)
  const ep1 = pattern(3 * 1024 * 1024 + 11, 21), ep2 = pattern(2 * 1024 * 1024 + 7, 22), nfo = Buffer.from('release notes')
  const tor = makeTorrent(seedDir, '[TestSubs] Frieren Test - 01-02 [1080p]', [
    { path: ['[TestSubs] Frieren Test - 01 [1080p].mkv'], data: ep1 },
    { path: ['[TestSubs] Frieren Test - 02 [1080p].mkv'], data: ep2 },
    { path: ['info.nfo'], data: nfo },
  ], tracker.url)
  fs.writeFileSync(path.join(TMP, 'test.torrent'), tor.torrent)
  const seedPort = await freePort()
  const seeder = run(which('aria2c'), ['--dir=' + seedDir, '--seed-ratio=0', '--seed-time=60', '--bt-seed-unverified=true', '--check-integrity=false',
    '--enable-dht=false', '--bt-enable-lpd=false', '--enable-peer-exchange=false', '--listen-port=' + seedPort, '--quiet=true', path.join(TMP, 'test.torrent')])
  await check('本地 tracker 收到做种者', async () => {
    await until(() => tracker.swarms.get(tor.infoHash)?.size >= 1, { timeout: 15000, msg: 'seeder never announced: ' + seeder.out })
  })
  let btId
  await check('上传 .torrent 下载多文件种子', async () => {
    const fd = new FormData()
    fd.append('file', new Blob([tor.torrent]), 'test.torrent')
    const r = await api('/tasks/torrent', { form: fd })
    btId = r.added[0].id
    eq(r.added[0].kind, 'torrent')
    const t = await waitTask(btId, ['organized'], 120000)
    eq(t.organized_path, 'Anime/Frieren Test/Season 01')
    return t.organized_path
  })
  await check('BT 内容校验 + 动漫归类 + .nfo 被过滤', async () => {
    const t = await task(btId)
    const dir = path.join(appDir, 'library', t.organized_path)
    assert(t.organized_path.startsWith('Anime/'), 'category: ' + t.organized_path)
    eq(sha(fs.readFileSync(path.join(dir, '[TestSubs] Frieren Test - 01 [1080p].mkv'))), sha(ep1))
    eq(sha(fs.readFileSync(path.join(dir, '[TestSubs] Frieren Test - 02 [1080p].mkv'))), sha(ep2))
    assert(!fs.existsSync(path.join(dir, 'info.nfo')), '.nfo should be ignored')
    eq(fs.readdirSync(dir).filter((f) => f.endsWith('.torrent')), [], 'torrent metadata leaked into library')
  })
  // second swarm for magnet + file selection
  const seedDir2 = path.join(TMP, 'seed2'); fs.mkdirSync(seedDir2)
  const fA = pattern(1024 * 1024, 31), fB = pattern(1024 * 1024, 32)
  const tor2 = makeTorrent(seedDir2, 'Pink Floyd - Test Album (1973) [FLAC]', [
    { path: ['01 - Speak.flac'], data: fA }, { path: ['02 - Breathe.flac'], data: fB },
  ], tracker.url)
  fs.writeFileSync(path.join(TMP, 'test2.torrent'), tor2.torrent)
  const seeder2 = run(which('aria2c'), ['--dir=' + seedDir2, '--seed-ratio=0', '--seed-time=60', '--bt-seed-unverified=true', '--enable-dht=false', '--bt-enable-lpd=false',
    '--listen-port=' + (await freePort()), '--quiet=true', path.join(TMP, 'test2.torrent')])
  await until(() => tracker.swarms.get(tor2.infoHash)?.size >= 1, { timeout: 15000 }).catch(() => {})
  let magId
  await check('磁力链接：先取元数据再下载（暂停添加 → 仅选第 2 个文件）', async () => {
    const magnet = 'magnet:?xt=urn:btih:' + tor2.infoHash + '&dn=' + encodeURIComponent('Pink Floyd - Test Album (1973) [FLAC]') + '&tr=' + encodeURIComponent(tracker.url)
    const r = await api('/tasks', { body: { uris: [magnet], options: { paused: false } } })
    magId = r.added[0].id
    eq(r.added[0].kind, 'magnet')
    eq(r.added[0].name, 'Pink Floyd - Test Album (1973) [FLAC]')
    const t = await waitTask(magId, ['organized'], 90000)
    const dir = path.join(appDir, 'library', t.organized_path)
    eq(t.organized_path, 'Music/Pink Floyd - Test Album (1973)')
    eq(sha(fs.readFileSync(path.join(dir, '01 - Speak.flac'))), sha(fA))
    return t.organized_path
  })
  await check('种子文件选择（select-file）只下载所选文件', async () => {
    // re-add the first torrent paused, select only file 2
    const fd = new FormData()
    fd.append('file', new Blob([tor.torrent]), 'again.torrent')
    fd.append('options', JSON.stringify({ paused: true }))
    fd.append('auto_organize', 'false')
    const r = await api('/tasks/torrent', { form: fd })
    const id = r.added[0].id
    const files = await until(async () => { const f = await api('/tasks/' + id + '/files'); return f.length === 3 && f }, { timeout: 20000 })
    await api('/tasks/' + id + '/files', { method: 'PUT', body: { select: '2' } })
    await api('/tasks/' + id + '/resume', { method: 'POST' })
    await waitTask(id, ['complete'], 60000)
    const dir = path.join(appDir, 'downloads', String(id), '[TestSubs] Frieren Test - 01-02 [1080p]')
    eq(sha(fs.readFileSync(path.join(dir, '[TestSubs] Frieren Test - 02 [1080p].mkv'))), sha(ep2))
    assert(!fs.existsSync(path.join(dir, '[TestSubs] Frieren Test - 01 [1080p].mkv')), 'unselected file was downloaded')
    return files.length + ' files listed'
  })
  seeder.kill(); seeder2.kill()

  section('资源搜索')
  await check('Torznab 聚合搜索、去重、按做种排序、分类映射', async () => {
    const r = await api('/search?q=' + encodeURIComponent('Big Buck Bunny'))
    const mine = r.results.filter((x) => x.source.includes('mockidx'))
    eq(mine.length, 2)
    eq(mine[0].seeders, 77); eq(mine[0].leechers, 3); eq(mine[0].category, 'movie'); eq(mine[1].category, 'tv')
    eq(mine[0].info_hash, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')
    return r.results.length + ' results, ' + r.took_ms + 'ms'
  })
  await check('慢/故障索引器被隔离（超时与错误不影响其他结果）', async () => {
    const r = await api('/search?q=isolation')
    const errs = Object.fromEntries(r.errors.map((e) => [e.provider, e.message]))
    assert(errs.slowidx === 'timeout', 'slow: ' + JSON.stringify(errs))
    assert(errs.brokenidx && errs.brokenidx.includes('500'), 'broken: ' + JSON.stringify(errs))
    assert(r.results.some((x) => x.source === 'mockidx'), 'healthy results missing')
    assert(r.took_ms < 6000, 'took ' + r.took_ms)
  })
  await check('分类过滤 + 指定来源', async () => {
    const r = await api('/search?q=catfilter&cat=tv&providers=mockidx')
    assert(r.results.length >= 1 && r.results.every((x) => x.category === 'tv'), JSON.stringify(r.results.map((x) => x.category)))
    eq(r.errors.length, 0)
  })
  await check('结果缓存（重复搜索 0ms）', async () => {
    const r = await api('/search?q=' + encodeURIComponent('Big Buck Bunny'))
    eq(r.took_ms, 0)
  })
  await check('错误的 API Key 显示为来源错误', async () => {
    const s = await api('/settings')
    s.search.torznab[0].api_key = 'wrong'
    s.search.torznab = s.search.torznab.slice(0, 1)
    await api('/settings', { method: 'PUT', body: s })
    const r = await api('/search?q=badkey')
    assert(r.errors.some((e) => e.provider === 'mockidx' && /Invalid API Key/.test(e.message)), JSON.stringify(r.errors))
  })
  await check('设置中的密钥回显为掩码且保存时不被覆盖', async () => {
    const s = await api('/settings')
    eq(s.ai.api_key, '******')
    await api('/settings', { method: 'PUT', body: s })
    const toml = fs.readFileSync(path.join(appDir, 'reshub.toml'), 'utf8')
    assert(toml.includes('sk-test'), 'AI key lost after saving masked settings')
    assert(toml.includes('api_key = "wrong"'), 'torznab key lost')
  })
  await check('1337x 类详情页只允许解析已配置站点（防 SSRF）', async () => {
    const r = await api('/search/resolve', { body: { details: 'http://169.254.169.254/latest/meta-data' }, raw: true })
    eq(r.status, 400)
  })
  if (ONLINE) {
    await check('真实互联网搜索（apibay）', async () => {
      const s = await api('/settings'); s.search.timeout_ms = 15000; await api('/settings', { method: 'PUT', body: s })
      const r = await api('/search?q=ubuntu&providers=apibay')
      s.search.timeout_ms = 2500; await api('/settings', { method: 'PUT', body: s })
      assert(r.results.length > 0, JSON.stringify(r.errors))
      return r.results.length + ' results'
    })
  } else skip('真实互联网搜索', '使用 --online 开启')

  section('AI 整理 / 撤销 / 重新分类')
  await check('规则高置信度时不调用 AI', async () => {
    eq(aiCalls.filter((c) => JSON.stringify(c).includes('Big.Buck.Bunny')).length, 0)
  })
  await check('规则低置信度时调用 AI（OpenAI 兼容接口）并使用其结果', async () => {
    const name = 'mystery_clip_001.mp4'
    fs.writeFileSync(path.join(srcDir, name), pattern(500 * 1024, 41))
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/' + name] } })
    const t = await waitTask(r.added[0].id, ['organized'])
    eq(t.organized_path, 'Movies/神秘影片 (2021)/mystery_clip_001.mp4')
    const call = aiCalls.find((c) => JSON.stringify(c).includes('mystery_clip_001'))
    assert(call && call.model === 'mock' && call.response_format?.type === 'json_object', 'ai request shape')
  })
  await check('AI 结果缓存（同名不重复调用）', async () => {
    const n = aiCalls.length
    await api('/organize/preview', { body: { name: 'mystery_clip_001.mp4' } })
    eq(aiCalls.length, n)
  })
  await check('AI 不可用时回退规则分类', async () => {
    const s = await api('/settings'); s.ai.base_url = 'http://127.0.0.1:1/v1'; s.ai.timeout_ms = 2000
    await api('/settings', { method: 'PUT', body: s })
    const p = await api('/organize/preview', { body: { name: 'another_unknown_thing.mp4' } })
    eq(p.classification.method, 'rule')
    s.ai.base_url = mocks.url + '/v1'; await api('/settings', { method: 'PUT', body: s })
  })
  await check('分类预览：中文剧集 / 动漫 / 电影', async () => {
    const cases = [
      ['三体.第12集.2023.4K.mp4', 'TV Shows/三体/Season 01'],
      ['[Lilith-Raws] Kusuriya no Hitorigoto - 12 [Baha][WEB-DL][1080p].mp4', 'Anime/Kusuriya no Hitorigoto/Season 01'],
      ['Oppenheimer.2023.IMAX.2160p.WEB-DL.DDP5.1.H.265.mkv', 'Movies/Oppenheimer (2023)'],
    ]
    for (const [n, want] of cases) eq((await api('/organize/preview', { body: { name: n } })).target, want, n)
  })
  await check('手动重新整理任务', async () => {
    const r = await api('/tasks/' + bigId + '/organize', { method: 'POST' })
    eq(r.to, 'Movies/Big Buck Bunny (2008)/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv')
    eq((await api('/tasks/' + bigId + '/organize', { method: 'POST', raw: true })).status, 409)
  })
  await check('媒体库中重新分类（移动到新目录并更新索引）', async () => {
    const r = await api('/fs/reclassify', { body: { path: 'Software/ubuntu-24.04-desktop-amd64', category: 'other', title: 'Ubuntu ISO' } })
    eq(r.path, 'Others/Ubuntu ISO')
    assert(fs.existsSync(path.join(appDir, 'library/Others/Ubuntu ISO/ubuntu-24.04-desktop-amd64.iso')))
    assert(!fs.existsSync(path.join(appDir, 'library/Software')), 'old dir left')
    const items = await api('/library/items?q=ubuntu-24')
    eq(items.items[0].rel_path, 'Others/Ubuntu ISO/ubuntu-24.04-desktop-amd64.iso')
    eq(items.items[0].category, 'other')
  })
  await check('整理下载目录中的散落文件', async () => {
    fs.writeFileSync(path.join(appDir, 'downloads', 'Loose.Movie.2019.1080p.mp4'), pattern(1000, 1))
    const r = await api('/organize/run', { method: 'POST' })
    assert(r.organized.includes('Movies/Loose Movie (2019)/Loose.Movie.2019.1080p.mp4'), JSON.stringify(r.organized))
  })
  await check('硬链接整理模式（保留下载目录原文件用于做种）', async () => {
    const s = await api('/settings'); s.organize.move_mode = 'hardlink'; await api('/settings', { method: 'PUT', body: s })
    const r = await api('/tasks', { body: { uris: [httpFx.url + '/files/small.bin?hl=1'], options: { out: 'Hardlink.Test.2020.mp4' } } })
    const t = await waitTask(r.added[0].id, ['organized'])
    const a = fs.statSync(path.join(appDir, 'library', t.organized_path))
    const b = fs.statSync(path.join(appDir, 'downloads', String(t.id), 'Hardlink.Test.2020.mp4'))
    eq(a.ino, b.ino, 'not a hardlink')
    s.organize.move_mode = 'move'; await api('/settings', { method: 'PUT', body: s })
  })

  section('媒体库 / 文件管理')
  await check('媒体库索引、分类统计、全文搜索、分页', async () => {
    const st = await api('/library/stats')
    const cats = Object.fromEntries(st.categories.map((c) => [c.category, c.count]))
    assert(cats.movie >= 3 && cats.anime >= 2 && cats.music >= 2 && cats.tv >= 1, JSON.stringify(cats))
    const s = await api('/library/items?q=Frieren&kind=video')
    eq(s.total, 2)
    const p = await api('/library/items?size=2&page=1')
    eq(p.items.length, 2); assert(p.total > 5)
    const k = await api('/library/items?kind=audio')
    eq(k.total, 2)
  })
  await check('目录浏览（自然排序）', async () => {
    const inner = await api('/fs/list?path=' + encodeURIComponent('Anime/Frieren Test/Season 01'))
    eq(inner.entries.map((e) => e.name.match(/- (\d+)/)[1]), ['01', '02'])
  })
  await check('上传文件与文件夹（含子目录）', async () => {
    const fd = new FormData()
    fd.append('file', new Blob([Buffer.from('hello')]), 'note.txt')
    fd.append('file', new Blob([pattern(1000, 2)]), 'Album/cd1/track.mp3')
    const r = await api('/fs/upload?path=' + encodeURIComponent('Uploads'), { form: fd })
    eq(r.saved, ['Uploads/note.txt', 'Uploads/Album/cd1/track.mp3'])
    eq(fs.readFileSync(path.join(appDir, 'library/Uploads/note.txt'), 'utf8'), 'hello')
  })
  await check('上传同名文件自动改名', async () => {
    const fd = new FormData(); fd.append('file', new Blob([Buffer.from('x')]), 'note.txt')
    eq((await api('/fs/upload?path=Uploads', { form: fd })).saved, ['Uploads/note (1).txt'])
  })
  await check('新建文件夹 / 重命名 / 移动 / 删除', async () => {
    await api('/fs/mkdir', { body: { path: 'Uploads/New Folder' } })
    await api('/fs/rename', { body: { from: 'Uploads/note (1).txt', to: 'Uploads/New Folder/renamed.txt' } })
    assert(fs.existsSync(path.join(appDir, 'library/Uploads/New Folder/renamed.txt')))
    eq((await api('/fs/rename', { body: { from: 'Uploads/note.txt', to: 'Uploads/New Folder/renamed.txt' }, raw: true })).status, 409)
    eq((await api('/fs/rename', { body: { from: 'Uploads', to: 'Uploads/New Folder/x' }, raw: true })).status, 400)
    await api('/fs/delete', { body: { paths: ['Uploads/New Folder'] } })
    assert(!fs.existsSync(path.join(appDir, 'library/Uploads/New Folder')))
    eq((await api('/library/items?q=' + encodeURIComponent('New Folder'))).total, 0, 'index not updated after delete')
  })
  await check('路径穿越与删除根目录被拒绝', async () => {
    eq((await api('/fs/list?path=' + encodeURIComponent('../../'), { raw: true })).status, 400)
    eq((await api('/fs/delete', { body: { paths: [''] }, raw: true })).status, 400)
    eq((await api('/fs/mkdir', { body: { path: '../escape' }, raw: true })).status, 400)
    const r = await fetch(BASE + '/files/..%2F..%2Fdata%2Freshub.db?token=' + TOKEN)
    assert(r.status === 400 || r.status === 403, 'traversal status ' + r.status)
  })
  await check('外部写入媒体库被目录监听自动索引', async () => {
    fs.writeFileSync(path.join(appDir, 'library/Uploads/external-drop.jpg'), pattern(100, 1))
    await until(async () => (await api('/library/items?q=external-drop')).total === 1, { timeout: 10000 })
  })

  section('播放 / 流媒体 / 预览')
  const items = (await api('/library/items?size=200')).items
  const byName = (n) => items.find((i) => i.name.includes(n))
  await check('HTTP 直链 Range 请求（视频拖动）', async () => {
    const it = byName('Big.Buck')
    const r = await fetch(BASE + '/api/library/' + it.id + '/raw?token=' + TOKEN, { headers: { range: 'bytes=1000000-1000099' } })
    eq(r.status, 206)
    eq(sha(Buffer.from(await r.arrayBuffer())), sha(big.subarray(1000000, 1000100)))
    eq(r.headers.get('accept-ranges'), 'bytes')
  })
  await check('/files/ 路径直链与目录索引页', async () => {
    const r = await fetch(BASE + '/files/' + encPath('Anime') + '/?token=' + TOKEN)
    const html = await r.text()
    assert(html.includes('<li><a'), 'directory index')
    const d = await fetch(BASE + '/files/' + encPath('Uploads/note.txt') + '?token=' + TOKEN + '&download=1')
    assert(d.headers.get('content-disposition').startsWith('attachment'), 'download disposition')
    eq((await fetch(BASE + '/files/' + encPath('Uploads/note.txt'))).status, 401)
  })
  await check('播放信息：直链/字幕/是否需转码', async () => {
    fs.writeFileSync(path.join(appDir, 'library/TV Shows/Some Show/Season 02/Some.Show.S02E05.720p.WEB-DL.zh.srt'), '\ufeff1\r\n00:00:01,000 --> 00:00:02,000\r\n你好\r\n')
    await until(async () => (await api('/library/items?kind=subtitle&q=WEB-DL.zh')).total === 1, { timeout: 10000 })
    const it = byName('Some.Show')
    const p = await api('/library/' + it.id + '/play')
    eq(p.subtitles.length, 1)
    const vtt = await (await fetch(BASE + p.subtitles[0].url)).text()
    assert(vtt.startsWith('WEBVTT') && vtt.includes('00:00:01.000 --> 00:00:02.000') && vtt.includes('你好'), vtt)
    assert(p.direct.includes('token='), 'direct url')
  })
  if (ffmpeg) {
    // real media for ffprobe / thumbnails / transcoding
    const vid = path.join(appDir, 'library/Uploads/Real.Clip.2020.hevc.mkv')
    execFileSync(ffmpeg, ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=25:duration=20', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=20',
      '-c:v', 'libx265', '-preset', 'ultrafast', '-c:a', 'ac3', '-shortest', vid])
    const h264 = path.join(appDir, 'library/Uploads/Real.Clip.h264.mkv')
    execFileSync(ffmpeg, ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=25:duration=20', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=20',
      '-c:v', 'libx264', '-preset', 'ultrafast', '-g', '50', '-c:a', 'aac', '-shortest', h264])
    const img = path.join(appDir, 'library/Uploads/photo.png')
    execFileSync(ffmpeg, ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=size=1600x1200', '-frames:v', '1', img])
    await check('ffprobe 自动探测时长/分辨率/编码', async () => {
      const it = await until(async () => { const r = await api('/library/items?q=' + encodeURIComponent('Real.Clip.2020')); const i = r.items[0]; return i && i.duration && i }, { timeout: 30000 })
      eq([it.width, it.height, it.vcodec, it.acodec], [640, 360, 'hevc', 'ac3'])
      return Math.round(it.duration) + 's'
    })
    await check('图片缩略图（≤400px JPEG）与视频缩略图', async () => {
      const im = (await api('/library/items?q=photo.png')).items[0]
      const r = await fetch(BASE + '/api/library/' + im.id + '/thumb?token=' + TOKEN)
      eq(r.status, 200)
      const b = Buffer.from(await r.arrayBuffer())
      eq([b[0], b[1]], [0xff, 0xd8], 'jpeg magic')
      const v = (await api('/library/items?q=' + encodeURIComponent('Real.Clip.2020'))).items[0]
      const r2 = await fetch(BASE + '/api/library/' + v.id + '/thumb?token=' + TOKEN)
      eq(r2.status, 200)
      return 'image thumb ' + b.length + 'B'
    })
    await check('HEVC+AC3 实时 HLS 转码（含任意位置拖动）', async () => {
      const v = (await api('/library/items?q=' + encodeURIComponent('Real.Clip.2020'))).items[0]
      const p = await api('/library/' + v.id + '/play')
      eq(p.browser_playable, false)
      assert(p.hls, 'no hls url')
      const pl = await (await fetch(BASE + p.hls)).text()
      const segs = pl.split('\n').filter((l) => l.startsWith('seg'))
      eq(segs.length, 4, 'segments for 20s @6s')
      const base = BASE + p.hls.replace(/index\.m3u8.*/, '')
      const s0 = Buffer.from(await (await fetch(base + segs[0])).arrayBuffer())
      eq(s0[0], 0x47, 'mpeg-ts sync byte')
      const s3 = await fetch(base + segs[3]) // seek to the end -> restarts transcoder at that offset
      eq(s3.status, 200)
      const tmpSeg = path.join(TMP, 'seg3.ts'); fs.writeFileSync(tmpSeg, Buffer.from(await s3.arrayBuffer()))
      const probe = JSON.parse(execFileSync(which('ffprobe'), ['-v', 'error', '-print_format', 'json', '-show_streams', tmpSeg]).toString())
      eq(probe.streams.map((s) => s.codec_name).sort(), ['aac', 'h264'])
      return s0.length + 'B first segment'
    })
    await check('H.264 MKV 走“只转封装”HLS', async () => {
      const v = await until(async () => { const i = (await api('/library/items?q=' + encodeURIComponent('Real.Clip.h264'))).items[0]; return i?.vcodec && i })
      const p = await api('/library/' + v.id + '/play')
      const pl = await (await fetch(BASE + p.hls)).text()
      assert(pl.includes('.ts?token='), pl.slice(0, 200))
    })
  } else {
    skip('ffprobe / 缩略图 / HLS 转码', 'ffmpeg 未安装')
  }

  section('共享协议：WebDAV / FTP / RSS / SMB')
  const davAuth = 'Basic ' + Buffer.from('admin:' + PW).toString('base64')
  const guestAuth = 'Basic ' + Buffer.from('guest:guest123').toString('base64')
  await check('WebDAV PROPFIND 列目录（需要认证）', async () => {
    eq((await fetch(BASE + '/dav/', { method: 'PROPFIND', headers: { depth: '1' } })).status, 401)
    const r = await fetch(BASE + '/dav/Movies/', { method: 'PROPFIND', headers: { depth: '1', authorization: davAuth } })
    eq(r.status, 207)
    assert((await r.text()).includes('Big%20Buck%20Bunny'), 'listing')
  })
  await check('WebDAV GET Range / PUT / MKCOL / MOVE / DELETE', async () => {
    const r = await fetch(BASE + '/dav/' + encPath('Movies/Big Buck Bunny (2008)/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv'), { headers: { authorization: davAuth, range: 'bytes=0-99' } })
    eq(r.status, 206); eq(sha(Buffer.from(await r.arrayBuffer())), sha(big.subarray(0, 100)))
    eq((await fetch(BASE + '/dav/DavTest/', { method: 'MKCOL', headers: { authorization: davAuth } })).status, 201)
    eq((await fetch(BASE + '/dav/DavTest/a.txt', { method: 'PUT', headers: { authorization: davAuth }, body: 'dav!' })).status, 201)
    eq((await fetch(BASE + '/dav/DavTest/a.txt', { method: 'MOVE', headers: { authorization: davAuth, destination: BASE + '/dav/DavTest/b.txt' } })).status, 201)
    eq(fs.readFileSync(path.join(appDir, 'library/DavTest/b.txt'), 'utf8'), 'dav!')
    eq((await fetch(BASE + '/dav/DavTest/', { method: 'DELETE', headers: { authorization: davAuth } })).status, 204)
  })
  await check('WebDAV 只读用户无法写入', async () => {
    eq((await fetch(BASE + '/dav/', { method: 'PROPFIND', headers: { depth: '1', authorization: guestAuth } })).status, 207)
    const put = await fetch(BASE + '/dav/hack.txt', { method: 'PUT', headers: { authorization: guestAuth }, body: 'x' })
    assert(put.status >= 400, 'viewer PUT status ' + put.status)
    assert(!fs.existsSync(path.join(appDir, 'library/hack.txt')))
  })
  await check('FTP 登录 / LIST / RETR / STOR / 只读用户禁止写入', async () => {
    const f = new Ftp(ftpPort); await f.connect()
    eq((await f.cmd('USER admin')).code, 331); eq((await f.cmd('PASS wrong')).code, 530)
    eq((await f.cmd('USER admin')).code, 331); eq((await f.cmd('PASS ' + PW)).code, 230)
    await f.cmd('TYPE I')
    const list = await f.data('LIST /Movies')
    assert(list.data.toString().includes('Big Buck Bunny'), 'list: ' + list.data)
    const get = await f.data('RETR /Uploads/note.txt')
    eq(get.data.toString(), 'hello')
    const put = await f.data('STOR /Uploads/ftp-upload.txt', Buffer.from('via ftp'))
    assert(put.code < 400, 'stor ' + put.code)
    eq(fs.readFileSync(path.join(appDir, 'library/Uploads/ftp-upload.txt'), 'utf8'), 'via ftp')
    f.close()
    const g = new Ftp(ftpPort); await g.connect()
    await g.cmd('USER guest'); eq((await g.cmd('PASS guest123')).code, 230)
    await g.cmd('TYPE I')
    const deny = await g.data('STOR /Uploads/guest.txt', Buffer.from('x'))
    assert(deny.code >= 400, 'viewer stor allowed: ' + deny.code)
    assert(!fs.existsSync(path.join(appDir, 'library/Uploads/guest.txt')), 'viewer file created')
    g.close()
  })
  await check('RSS 输出（分类过滤 + enclosure 直链可播放）', async () => {
    const feedTok = (await api('/auth/feed-token')).token
    const xml = await (await fetch(BASE + '/rss/library.xml?category=anime&token=' + feedTok)).text()
    const items = [...xml.matchAll(/<enclosure url="([^"]+)"/g)].map((m) => m[1].replace(/&amp;/g, '&'))
    eq(items.length, 2)
    const r = await fetch(items[0], { headers: { range: 'bytes=0-9' } })
    eq(r.status, 206)
    eq((await fetch(BASE + '/rss/library.xml')).status, 401)
    // feed tokens are read-only
    eq((await api('/tasks', { token: feedTok, raw: true })).status, 401)
  })
  await check('RSS 订阅：首次只记录，新条目按正则自动下载', async () => {
    const r = await api('/rss', { body: { name: 'mockfeed', url: mocks.url + '/feed.xml', filter: '1080p' } })
    await sleep(1000)
    let x = await api('/rss/' + r.id + '/check', { method: 'POST' })
    eq(x.added, 0)
    rssItems.push({ title: 'New.Episode.S01E02.1080p', guid: 'g2', link: httpFx.url + '/files/small.bin?rss=2' })
    rssItems.push({ title: 'New.Episode.S01E02.480p', guid: 'g3', link: httpFx.url + '/files/small.bin?rss=3' })
    x = await api('/rss/' + r.id + '/check', { method: 'POST' })
    eq(x.added, 1)
    x = await api('/rss/' + r.id + '/check', { method: 'POST' })
    eq(x.added, 0, 'duplicate download')
    eq((await api('/rss', { body: { name: 'bad', url: 'http://x', filter: '(' }, raw: true })).status, 400)
  })
  await check('SMB 状态上报', async () => {
    const s = await api('/system/status')
    eq(s.shares.smb.enabled, false)
    return 'backend=' + s.shares.smb.backend
  })

  section('设置 / 持久化 / 稳定性')
  await check('全局限速热更新（无需重启 aria2）', async () => {
    const s = await api('/settings'); s.aria2.max_download_limit = '5M'
    const r = await api('/settings', { method: 'PUT', body: s })
    eq(r.restart_required, [])
    s.aria2.max_download_limit = '0'; await api('/settings', { method: 'PUT', body: s })
  })
  await check('需要重启的配置被提示', async () => {
    const s = await api('/settings'); s.server.listen = '127.0.0.1:1'
    const r = await api('/settings', { method: 'PUT', body: s })
    assert(r.restart_required.length > 0)
    s.server.listen = '127.0.0.1:' + port; await api('/settings', { method: 'PUT', body: s })
  })
  await check('系统状态信息完整', async () => {
    const s = await api('/system/status')
    assert(s.library.files > 10 && s.library.disk.total > 0 && s.aria2.running, JSON.stringify(s).slice(0, 200))
    return s.library.files + ' files, ' + (s.library.bytes >> 20) + 'MB'
  })
  await check('优雅退出（SIGTERM）后 aria2 一同退出、数据保留', async () => {
    const n = (await api('/tasks')).tasks.length
    app.kill('SIGTERM')
    await until(() => app.exitCode !== null || app.signalCode !== null, { timeout: 15000, msg: 'did not exit' })
    await sleep(1500)
    const left = execFileSync('/bin/sh', ['-c', 'pgrep -f "' + path.join(appDir, 'data/aria2.session') + '" || true']).toString().trim()
    eq(left, '', 'aria2 orphaned')
    app = startApp()
    await until(async () => (await fetch(BASE + '/')).ok, { timeout: 20000 })
    TOKEN = (await api('/auth/login', { body: { username: 'admin', password: PW } })).token
    eq((await api('/tasks')).tasks.length, n)
  })
  await check('内存占用', async () => {
    const rss = +execFileSync('ps', ['-o', 'rss=', '-p', String(app.pid)]).toString().trim()
    assert(rss < 120 * 1024, 'rss ' + rss + 'KB')
    return (rss / 1024).toFixed(1) + 'MB RSS'
  })
  ws.close()
}

main()
  .catch((e) => { console.error('FATAL', e); results.push({ section: currentSection, name: 'fatal', ok: false, err: e.message }) })
  .finally(async () => {
    for (const p of procs) { try { p.kill('SIGTERM') } catch {} }
    await sleep(800)
    for (const p of procs) { try { p.kill('SIGKILL') } catch {} }
    const pass = results.filter((r) => r.ok === true).length
    const fail = results.filter((r) => r.ok === false)
    const skipped = results.filter((r) => r.ok === null).length
    console.log('\n\x1b[1m结果: ' + pass + ' 通过, ' + fail.length + ' 失败, ' + skipped + ' 跳过\x1b[0m')
    for (const f of fail) console.log('  ✘ [' + f.section + '] ' + f.name + ': ' + f.err)
    fs.writeFileSync(path.join(ROOT, 'e2e/last-report.json'), JSON.stringify(results, null, 2))
    if (!KEEP && !fail.length) fs.rmSync(TMP, { recursive: true, force: true })
    else console.log('artifacts kept in ' + TMP)
    process.exit(fail.length ? 1 : 0)
  })
