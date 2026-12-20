export type Task = {
  id: number; gid: string | null; source: string; kind: string; name: string; status: string
  total: number; completed: number; error: string | null; options: string; auto_organize: boolean
  content_path: string | null; organized_path: string | null; created_at: string; finished_at: string | null
}
export type Live = { id: number; status: string; total: number; completed: number; speed: number; upload_speed: number; connections: number; seeders: number; name: string }
export type SearchResult = {
  title: string; size: number; seeders: number; leechers: number; magnet: string | null; torrent_url: string | null
  details: string | null; info_hash: string | null; source: string; category: string; published: string | null
}
export type Item = {
  id: number; rel_path: string; name: string; category: string; kind: string; ext: string; size: number; mtime: number
  added_at: string; duration: number | null; width: number | null; height: number | null; vcodec: string | null; acodec: string | null
}
export type DirEntry = { name: string; path: string; is_dir: boolean; size: number; mtime: number; kind: string; id: number | null; children: number | null }

const normTitle = (t: string) => t.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '')

/**
 * Merge incoming search results into an existing list, mirroring the server's `merge`: de-duplicate by
 * info hash (or normalized title + size in MiB), keep max seeders/leechers, fill missing links, join sources.
 */
export function mergeResults(base: SearchResult[], incoming: SearchResult[]): SearchResult[] {
  const keyOf = (r: SearchResult) => r.info_hash?.toLowerCase() || `${normTitle(r.title)}:${Math.floor(r.size / (1024 * 1024))}`
  const out = base.slice()
  const idx = new Map(out.map((r, i) => [keyOf(r), i]))
  for (const r of incoming) {
    const k = keyOf(r)
    const i = idx.get(k)
    if (i === undefined) { idx.set(k, out.length); out.push(r); continue }
    const e = out[i]
    const sources = e.source.split(', ')
    out[i] = {
      ...e,
      seeders: Math.max(e.seeders, r.seeders), leechers: Math.max(e.leechers, r.leechers),
      magnet: e.magnet || r.magnet, torrent_url: e.torrent_url || r.torrent_url, size: e.size || r.size,
      source: sources.includes(r.source) ? e.source : `${e.source}, ${r.source}`,
    }
  }
  return out
}

const TOKEN_KEY = 'reshub_token'
export const auth = {
  get token() { return localStorage.getItem(TOKEN_KEY) || '' },
  set(t: string) { localStorage.setItem(TOKEN_KEY, t) },
  clear() { localStorage.removeItem(TOKEN_KEY) },
}

export class ApiError extends Error {
  constructor(public status: number, message: string) { super(message) }
}

let onUnauthorized: () => void = () => {}
export function setUnauthorizedHandler(f: () => void) { onUnauthorized = f }

export async function api<T = any>(path: string, opts: { method?: string; body?: unknown; form?: FormData } = {}): Promise<T> {
  const headers: Record<string, string> = {}
  if (auth.token) headers.Authorization = 'Bearer ' + auth.token
  let body: BodyInit | undefined
  if (opts.form) body = opts.form
  else if (opts.body !== undefined) { headers['Content-Type'] = 'application/json'; body = JSON.stringify(opts.body) }
  const r = await fetch('/api' + path, { method: opts.method || (body ? 'POST' : 'GET'), headers, body })
  if (r.status === 401 && !path.startsWith('/auth/login')) { auth.clear(); onUnauthorized() }
  const text = await r.text()
  const data = text ? (() => { try { return JSON.parse(text) } catch { return text } })() : null
  if (!r.ok) throw new ApiError(r.status, (data && data.message) || r.statusText)
  return data as T
}

/** Append the auth token to a media URL so <img>/<video> can load it. */
export function withToken(url: string, token = auth.token) {
  return url + (url.includes('?') ? '&' : '?') + 'token=' + encodeURIComponent(token)
}

export function encodePath(p: string) {
  return p.split('/').map(encodeURIComponent).join('/')
}

export function fmtBytes(n: number | null | undefined): string {
  if (!n || n < 0) return '0 B'
  const u = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  const i = Math.min(Math.floor(Math.log(n) / Math.log(1024)), u.length - 1)
  return (n / Math.pow(1024, i)).toFixed(i === 0 ? 0 : n / Math.pow(1024, i) >= 100 ? 0 : 1) + ' ' + u[i]
}

export function fmtSpeed(n: number) { return fmtBytes(n) + '/s' }

export function fmtDuration(sec: number | null | undefined): string {
  if (sec == null || !isFinite(sec) || sec < 0) return '∞'
  sec = Math.round(sec)
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60
  if (h > 24 * 30) return '∞'
  return (h ? h + ':' + String(m).padStart(2, '0') : String(m)) + ':' + String(s).padStart(2, '0')
}

export function eta(total: number, done: number, speed: number) {
  if (!speed || total <= 0) return null
  return (total - done) / speed
}

export const CATEGORIES: { key: string; label: string }[] = [
  { key: 'movie', label: '电影' }, { key: 'tv', label: '剧集' }, { key: 'anime', label: '动漫' },
  { key: 'music', label: '音乐' }, { key: 'book', label: '图书' }, { key: 'software', label: '软件' },
  { key: 'game', label: '游戏' }, { key: 'image', label: '图片' }, { key: 'document', label: '文档' }, { key: 'other', label: '其他' },
]
export const catLabel = (k: string) => CATEGORIES.find(c => c.key === k)?.label || k || '未分类'

/** Decide how to play a file in the browser: direct when the codecs are supported, else HLS transcode. */
export function choosePlayback(info: { browser_playable: boolean; hls: string | null; direct: string; item: Item }, canPlay: (mime: string) => boolean): { mode: 'direct' | 'hls' | 'none'; url: string } {
  const it = info.item
  if (info.browser_playable) return { mode: 'direct', url: info.direct }
  // container not whitelisted but browser may still cope (e.g. mkv with h264 in Chrome)
  if (it.ext === 'mkv' && (it.vcodec === 'h264' || it.vcodec === 'hevc') && ['aac', 'mp3', 'opus', null].includes(it.acodec) && canPlay('video/x-matroska')) {
    return { mode: 'direct', url: info.direct }
  }
  if (info.hls) return { mode: 'hls', url: info.hls }
  return { mode: 'direct', url: info.direct }
}

export function timeAgo(iso: string | number | null | undefined): string {
  if (!iso) return '-'
  const t = typeof iso === 'number' ? iso * 1000 : new Date(iso).getTime()
  const s = Math.round((Date.now() - t) / 1000)
  if (s < 60) return '刚刚'
  if (s < 3600) return Math.floor(s / 60) + ' 分钟前'
  if (s < 86400) return Math.floor(s / 3600) + ' 小时前'
  if (s < 86400 * 30) return Math.floor(s / 86400) + ' 天前'
  return new Date(t).toLocaleDateString()
}

export async function copyText(text: string) {
  try { await navigator.clipboard.writeText(text); return true } catch {
    // clipboard API is unavailable on plain http (non-localhost) origins
    const ta = document.createElement('textarea'); ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0'
    document.body.appendChild(ta); ta.select()
    const ok = document.execCommand('copy'); ta.remove(); return ok
  }
}
