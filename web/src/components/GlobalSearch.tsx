import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowDownUp, Check, Copy, Download, ExternalLink, Globe, HardDrive, Search as SearchIcon, SlidersHorizontal, TriangleAlert, X } from 'lucide-react'
import { api, auth, catLabel, CATEGORIES, copyText, fmtBytes, fmtDuration, Item, mergeResults, SearchResult } from '../api'
import { Badge, Button, Chip, cn, Empty, IconButton, Menu, Spinner, toast, usePersisted } from '../ui'
import Preview, { PreviewTarget } from './Preview'
import { Thumb } from './FileIcon'

type Sort = 'seeders' | 'size' | 'date'
const LOCAL_PAGE = 24
const WEB_PAGE = 60
const PREVIEWABLE = ['video', 'audio', 'image', 'document', 'book', 'subtitle']

/**
 * Site-wide search: one query hits the local media library and every internet source at once,
 * and the results are shown together (local files first, then merged internet results).
 */
export default function GlobalSearch({ query, nonce, isAdmin, go, onPick, onClose }: {
  query: string; nonce: number; isAdmin: boolean; go: (page: string, arg?: string) => void; onPick: (q: string) => void; onClose: () => void
}) {
  const [cat, setCat] = useState('')
  const [history, setHistory] = usePersisted<string[]>('reshub_search_history', [])
  const [providers, setProviders] = useState<string[]>([])
  const [selected, setSelected] = usePersisted<string[]>('reshub_search_sources', [])
  const active = selected.filter((p) => providers.includes(p))

  // ---- local
  const [local, setLocal] = useState<{ items: Item[]; total: number } | null>(null)
  const [localLoading, setLocalLoading] = useState(false)
  const [localPage, setLocalPage] = useState(1)
  const [preview, setPreview] = useState<PreviewTarget | null>(null)

  // ---- web
  const [sort, setSort] = useState<Sort>('seeders')
  const [webLoading, setWebLoading] = useState(false)
  const [res, setRes] = useState<{ results: SearchResult[]; errors: { provider: string; message: string }[]; took_ms: number } | null>(null)
  const [progress, setProgress] = useState<Record<string, { count: number; error?: string | null } | null>>({})
  const [showErrors, setShowErrors] = useState(false)
  const [sourceFilter, setSourceFilter] = useState('')
  const [busy, setBusy] = useState<string | null>(null)
  const [added, setAdded] = useState<Set<string>>(new Set())
  const [shown, setShown] = useState(WEB_PAGE)
  const runId = useRef(0)

  useEffect(() => { api<string[]>('/search/providers').then(setProviders).catch(() => {}) }, [])

  const loadLocal = async (term: string, c: string, p: number) => {
    setLocalLoading(true)
    try {
      const r = await api(`/library/items?category=${c}&q=${encodeURIComponent(term)}&page=${p}&size=${LOCAL_PAGE}`)
      setLocal((prev) => ({ items: p === 1 || !prev ? r.items : [...prev.items, ...r.items], total: r.total })); setLocalPage(p)
    } catch (e: any) { toast.error('本地搜索失败：' + e.message); setLocal({ items: [], total: 0 }) } finally { setLocalLoading(false) }
  }

  const runWeb = async (term: string, c: string) => {
    const id = ++runId.current
    setWebLoading(true); setShowErrors(false); setSourceFilter(''); setProgress({}); setRes(null); setShown(WEB_PAGE)
    const started = performance.now()
    try {
      const r = await fetch(`/api/search/stream?q=${encodeURIComponent(term)}&cat=${c}&providers=${active.join(',')}`, { headers: auth.token ? { Authorization: 'Bearer ' + auth.token } : {} })
      if (!r.ok || !r.body) throw new Error((await r.json().catch(() => null))?.message || r.statusText)
      const reader = r.body.pipeThrough(new TextDecoderStream()).getReader()
      let buf = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        buf += value
        let nl: number
        while ((nl = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, nl).trim(); buf = buf.slice(nl + 1)
          if (!line || id !== runId.current) continue
          const ev = JSON.parse(line)
          if (ev.type === 'start') setProgress(Object.fromEntries(ev.providers.map((p: string) => [p, ev.cached ? { count: -1 } : null])))
          else if (ev.type === 'provider') {
            setProgress((s) => ({ ...s, [ev.provider]: { count: ev.count, error: ev.error } }))
            // show each source's results as soon as it answers; the final `done` replaces them with the server-merged list
            setRes((prev) => ({
              results: mergeResults(prev?.results || [], ev.results || []),
              errors: ev.error ? [...(prev?.errors || []), { provider: ev.provider, message: ev.error }] : prev?.errors || [],
              took_ms: Math.round(performance.now() - started),
            }))
          }
          else if (ev.type === 'done') setRes({ results: ev.results, errors: ev.errors, took_ms: ev.took_ms })
        }
      }
    } catch (e: any) { if (id === runId.current) { toast.error('网络搜索失败：' + e.message); setRes({ results: [], errors: [], took_ms: 0 }) } } finally { if (id === runId.current) setWebLoading(false) }
  }

  // run both searches whenever a new query is submitted or the category changes
  useEffect(() => {
    if (!query) return
    setHistory([query, ...history.filter((h) => h !== query)].slice(0, 8))
    loadLocal(query, cat, 1)
    runWeb(query, cat)
    return () => { runId.current++ }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, nonce, cat])

  const sorted = useMemo(() => {
    const r = (res?.results || []).filter((x) => !sourceFilter || x.source.split(', ').includes(sourceFilter))
    if (sort === 'size') r.sort((a, b) => b.size - a.size)
    else if (sort === 'date') r.sort((a, b) => (Date.parse(b.published || '') || 0) - (Date.parse(a.published || '') || 0))
    else r.sort((a, b) => b.seeders - a.seeders)
    return r
  }, [res, sort, sourceFilter])
  useEffect(() => setShown(WEB_PAGE), [sort, sourceFilter])
  const bySource = useMemo(() => {
    const m: Record<string, number> = {}
    for (const r of res?.results || []) for (const s of r.source.split(', ')) m[s] = (m[s] || 0) + 1
    return Object.entries(m).sort((a, b) => b[1] - a[1])
  }, [res])

  const linkOf = async (r: SearchResult): Promise<string> => {
    if (r.magnet) return r.magnet
    if (r.torrent_url) return r.torrent_url
    if (r.details) { const x = await api('/search/resolve', { body: { details: r.details } }); r.magnet = x.magnet; return x.magnet }
    throw new Error('无可用链接')
  }
  // results without a hash can share a title (e.g. archive.org items), so include the link and size too
  const key = (r: SearchResult) => r.info_hash || [r.title, r.size, r.magnet || r.torrent_url || r.details || ''].join('|')
  const download = async (r: SearchResult) => {
    setBusy(key(r))
    try {
      await api('/tasks', { body: { uris: [await linkOf(r)] } })
      setAdded((s) => new Set(s).add(key(r)))
      toast.success('已加入下载', { label: '查看', onClick: () => go('downloads') })
    } catch (e: any) { toast.error(e.message) } finally { setBusy(null) }
  }
  const copy = async (r: SearchResult) => { try { if (await copyText(await linkOf(r))) toast.success('链接已复制') } catch (e: any) { toast.error(e.message) } }

  const openLocal = (i: Item) => PREVIEWABLE.includes(i.kind) ? setPreview({ id: i.id, name: i.name, kind: i.kind }) : go('files', dirOf(i.rel_path))
  const navList = (local?.items || []).filter((i) => preview && i.kind === preview.kind).map((i) => ({ id: i.id, name: i.name, kind: i.kind }))

  // ---------------------------------------------------------------- empty query
  if (!query) {
    return (
      <div className="mx-auto max-w-3xl pt-2">
        <div className="mb-6 flex items-center justify-between">
          <h1 className="text-xl font-semibold tracking-tight">搜索</h1>
          <IconButton label="关闭搜索" icon={<X className="size-5" />} onClick={onClose} />
        </div>
        <p className="text-sm text-muted">输入片名、剧名或关键词后回车，从 {providers.length ? `${providers.length} 个` : ''}网络来源中查找，点 <Download className="inline size-3.5" /> 即可下载；媒体库里已有的也会一并列出。</p>
        {history.length > 0 && (
          <div className="mt-6">
            <div className="mb-2 flex items-center justify-between text-sm text-muted"><span>最近搜索</span><button onClick={() => setHistory([])} className="hover:text-fg">清除</button></div>
            <div className="flex flex-wrap gap-2">{history.map((h) => <Chip key={h} onClick={() => onPick(h)}>{h}</Chip>)}</div>
          </div>
        )}
        <p className="mt-10 text-center text-xs text-muted">网络结果来自第三方公开索引，请仅下载你有权获取的内容。</p>
      </div>
    )
  }

  const total = Object.keys(progress).length
  const finished = Object.values(progress).filter(Boolean).length
  const showLocal = true, showWeb = true
  const sortLabel = { seeders: '做种数', size: '大小', date: '发布时间' }[sort]

  return (
    <div>
      <div className="mb-4 flex flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate text-xl font-semibold tracking-tight md:text-2xl">“{query}” 的搜索结果</h1>
          <p className="mt-0.5 text-sm text-muted">
            找到 {res ? res.results.length : webLoading ? '…' : 0} 个可下载资源{local && local.total > 0 ? `，媒体库里已有 ${local.total} 个相关文件` : ''}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <IconButton label="关闭搜索" variant="secondary" icon={<X className="size-4" />} onClick={onClose} className="max-md:hidden" />
        </div>
      </div>

      <div className="no-scrollbar -mx-3 mb-5 flex gap-2 overflow-x-auto px-3 sm:mx-0 sm:px-0">
        <Chip active={!cat} onClick={() => setCat('')}>全部分类</Chip>
        {CATEGORIES.slice(0, 7).map((c) => <Chip key={c.key} active={cat === c.key} onClick={() => setCat(cat === c.key ? '' : c.key)}>{c.label}</Chip>)}
        {providers.length > 1 && (
          <Menu items={providers.map((p) => ({ label: p, icon: active.length === 0 || active.includes(p) ? <Check /> : <span className="inline-block size-4" />, onClick: () => {
            const cur = active.length ? active : providers
            const next = cur.includes(p) ? cur.filter((x) => x !== p) : [...cur, p]
            // [] means "all"; unticking the last source would silently re-enable everything
            if (!next.length) { toast.error('至少保留一个来源'); return }
            setSelected(next.length === providers.length ? [] : next)
          } }))} trigger={(open) => (
            <button type="button" onClick={open} className="ml-auto flex h-8 shrink-0 items-center gap-1.5 rounded-full border border-line bg-surface px-3 text-[13px] text-muted hover:text-fg">
              <SlidersHorizontal className="size-3.5" />{active.length ? `${active.length} 个网络来源` : `全部 ${providers.length} 个网络来源`}
            </button>
          )} />
        )}
      </div>

      {/* ------------------------------------------------ web */}
      {showWeb && (
        <section className="mb-8">
          <SectionTitle icon={<Globe />} title="可下载" count={res?.results.length} loading={webLoading}
            extra={res && res.results.length > 0 && (
              <Menu items={(['seeders', 'size', 'date'] as Sort[]).map((s) => ({ label: { seeders: '做种数', size: '大小', date: '发布时间' }[s], icon: sort === s ? <Check /> : <span className="inline-block size-4" />, onClick: () => setSort(s) }))}
                trigger={(open) => <button onClick={open} className="flex items-center gap-1 rounded-md px-2 py-1 text-sm text-muted hover:bg-surface-2 hover:text-fg"><ArrowDownUp className="size-3.5" />{sortLabel}</button>} />
            )} />

          {providers.length === 0 && !webLoading && !res?.results.length && (
            <Empty icon={<SearchIcon />} title="还没有可用的网络搜索来源">{isAdmin ? <>到 <a className="cursor-pointer text-primary" onClick={() => go('settings', 'search')}>设置 → 搜索</a> 启用内置来源，或添加 Jackett / Prowlarr 的 Torznab 地址。</> : '请联系管理员配置搜索来源。'}</Empty>
          )}

          {webLoading && total > 0 && (
            <div className="mb-3">
              <div className="h-0.5 overflow-hidden rounded-full bg-surface-2"><div className="h-full bg-primary transition-all" style={{ width: `${(finished / total) * 100}%` }} /></div>
              <div className="mt-1.5 text-xs text-muted">正在搜索 {finished}/{total} 个来源，结果会陆续出现…</div>
            </div>
          )}
          {webLoading && !res && total === 0 && <div className="flex justify-center py-10"><Spinner className="size-6" /></div>}

          {res && (providers.length > 0 || res.results.length > 0) && (
            <>
              {!webLoading && (
                <div className="mb-3 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
                  <span>{bySource.length} 个来源有结果 · 按{sortLabel}排序，绿色圆点表示下载会更快</span>
                  {bySource.length > 1 && (
                    <Menu items={[{ label: '全部来源', icon: !sourceFilter ? <Check /> : <span className="inline-block size-4" />, onClick: () => setSourceFilter('') },
                      ...bySource.map(([src, n]) => ({ label: `${src}（${n}）`, icon: sourceFilter === src ? <Check /> : <span className="inline-block size-4" />, onClick: () => setSourceFilter(src) }))]}
                      trigger={(open) => <button onClick={open} className={cn('rounded px-1 hover:text-fg', sourceFilter && 'text-primary')}>{sourceFilter ? `仅看 ${sourceFilter}` : '按来源筛选'}</button>} />
                  )}
                  {res.errors.length > 0 && <button onClick={() => setShowErrors(!showErrors)} className="inline-flex items-center gap-1 text-warning"><TriangleAlert className="size-3" />{res.errors.length} 个来源失败</button>}
                </div>
              )}
              {showErrors && (
                <div className="mb-3 space-y-1 rounded-xl border border-warning/30 bg-warning/8 p-3 text-xs">
                  {res.errors.map((e) => <div key={e.provider} className="break-all"><b className="text-warning">{e.provider}</b> <span className="text-muted">{e.message}</span></div>)}
                </div>
              )}
              {sorted.length === 0 ? (webLoading ? null : <div className="rounded-xl border border-dashed border-line px-4 py-6 text-center text-sm text-muted">网络上没有找到结果，换个关键词或检查网络代理设置</div>) : (
                <ul className="divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface">
                  {sorted.slice(0, shown).map((r) => {
                    const k = key(r)
                    const health = r.seeders > 20 ? 'bg-success' : r.seeders > 0 ? 'bg-warning' : 'bg-danger'
                    return (
                      <li key={k} className="flex items-center gap-3 px-3 py-3 hover:bg-surface-2/50 sm:px-4">
                        <div className="min-w-0 flex-1">
                          <div className="line-clamp-2 break-words text-[14px] leading-snug sm:line-clamp-1" title={r.title}>{r.title}</div>
                          <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted">
                            <span className="inline-flex items-center gap-1.5"><span className={cn('size-2 rounded-full', health)} />{r.seeders} 做种 · {r.leechers} 下载</span>
                            {r.size > 0 && <span>{fmtBytes(r.size)}</span>}
                            {r.category && <Badge tone="primary">{catLabel(r.category)}</Badge>}
                            {fmtDate(r.published) && <span title={r.published || ''}>{fmtDate(r.published)}</span>}
                            <span className="hidden truncate sm:inline">来自 {r.source}</span>
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-0.5">
                          <IconButton label="复制链接" icon={<Copy className="size-4" />} onClick={() => copy(r)} className={cn(isAdmin && 'max-sm:hidden')} />
                          {r.details && <a href={r.details} target="_blank" rel="noreferrer" className="hidden size-9 items-center justify-center rounded-lg text-muted hover:bg-surface-2 hover:text-fg sm:flex" title="详情页"><ExternalLink className="size-4" /></a>}
                          {isAdmin && (added.has(k)
                            ? <Button size="icon" variant="soft" aria-label="已添加" onClick={() => go('downloads')}><Check className="size-4" /></Button>
                            : <Button size="icon" variant="primary" aria-label="下载" loading={busy === k} icon={busy === k ? undefined : <Download className="size-4" />} onClick={() => download(r)} />)}
                        </div>
                      </li>
                    )
                  })}
                </ul>
              )}
              {sorted.length > shown && (
                <div className="mt-3 flex justify-center">
                  <Button size="sm" onClick={() => setShown(shown + WEB_PAGE * 2)}>显示更多（剩余 {sorted.length - shown}）</Button>
                </div>
              )}
            </>
          )}
        </section>
      )}

      {/* ------------------------------------------------ local */}
      {showLocal && local && local.items.length > 0 && (
        <section className="mb-8">
          <SectionTitle icon={<HardDrive />} title="媒体库里已有" count={local?.total} loading={localLoading && !local} />
          {!local ? <div className="flex justify-center py-10"><Spinner className="size-6" /></div>
            : local.items.length === 0 ? <div className="rounded-xl border border-dashed border-line px-4 py-6 text-center text-sm text-muted">媒体库中没有匹配的文件</div>
            : <>
              <div className={cn('grid grid-cols-3 gap-x-3 gap-y-4 sm:grid-cols-4 md:grid-cols-6 lg:grid-cols-8', localLoading && 'opacity-60')}>
                {local.items.map((i) => (
                  <button key={i.id} onClick={() => openLocal(i)} className="group text-left" title={i.rel_path}>
                    <div className="relative overflow-hidden rounded-lg ring-1 ring-line transition group-hover:ring-2 group-hover:ring-primary/60">
                      <Thumb id={i.id} kind={i.kind} className="aspect-[3/4] w-full" />
                      {i.kind === 'video' && i.duration && <span className="absolute bottom-1 right-1 rounded bg-black/70 px-1 py-0.5 text-[10px] font-medium text-white tabular-nums">{fmtDuration(i.duration)}</span>}
                    </div>
                    <div className="mt-1.5 line-clamp-2 text-xs font-medium leading-snug">{i.name}</div>
                    <div className="mt-0.5 truncate text-[11px] text-muted">{catLabel(i.category)} · {fmtBytes(i.size)}</div>
                  </button>
                ))}
              </div>
              <div className="mt-3 flex items-center justify-center gap-2">
                {local.items.length < local.total && <Button size="sm" loading={localLoading} onClick={() => loadLocal(query, cat, localPage + 1)}>加载更多（剩余 {local.total - local.items.length}）</Button>}
              </div>
            </>}
        </section>
      )}

      <Preview target={preview} list={navList} onClose={() => setPreview(null)} onNavigate={setPreview} />
    </div>
  )
}

function fmtDate(s?: string | null) {
  const t = Date.parse(s || '')
  if (!t) return ''
  const d = new Date(t)
  return d.getFullYear() === new Date().getFullYear() ? `${d.getMonth() + 1}月${d.getDate()}日` : `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

function dirOf(rel: string) { return rel.split('/').slice(0, -1).join('/') }

function SectionTitle({ icon, title, count, loading, extra }: { icon: React.ReactNode; title: string; count?: number; loading?: boolean; extra?: React.ReactNode }) {
  return (
    <div className="mb-3 flex items-center justify-between gap-2">
      <h2 className="flex items-center gap-2 text-[15px] font-semibold [&_svg]:size-[18px] [&_svg]:text-muted">
        {icon}{title}{count !== undefined && <span className="text-sm font-normal text-muted">{count}</span>}{loading && <Spinner className="size-3.5" />}
      </h2>
      {extra}
    </div>
  )
}