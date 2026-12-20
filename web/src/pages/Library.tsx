import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowDownUp, Check, Clapperboard, Film, FolderOpen, LayoutGrid, Search, X } from 'lucide-react'
import { api, catLabel, CATEGORIES, fmtBytes, fmtDuration, Item } from '../api'
import { Chip, cn, Empty, Menu, Segmented, Spinner } from '../ui'
import Preview, { PreviewTarget } from '../components/Preview'
import { Thumb } from '../components/FileIcon'
import { useEvents } from '../ws'
import type { PageProps } from '../App'

const KINDS = [{ value: '', label: '所有类型' }, { value: 'video', label: '视频' }, { value: 'audio', label: '音频' }, { value: 'image', label: '图片' }, { value: 'book', label: '电子书' }, { value: 'document', label: '文档' }, { value: 'software', label: '安装包' }, { value: 'archive', label: '压缩包' }]
const SORTS = [{ value: '', label: '最新加入' }, { value: 'name', label: '名称' }, { value: 'size', label: '大小' }, { value: 'mtime', label: '修改时间' }]
const PAGE = 60
const VIEW_KEY = 'reshub_library_view'

/** Which view of the 媒体库 section was used last ('library' = media grid, 'files' = folder browser). */
export function libraryView(): 'library' | 'files' {
  try { return localStorage.getItem(VIEW_KEY) === 'files' ? 'files' : 'library' } catch { return 'library' }
}

/** Switch between the two views of the merged 媒体库 / 文件 section. */
export function LibraryTabs({ value, go, extra }: { value: 'library' | 'files'; go: PageProps['go']; extra?: React.ReactNode }) {
  useEffect(() => { try { localStorage.setItem(VIEW_KEY, value) } catch {} }, [value])
  return (
    <div className="mb-3 flex items-center justify-between gap-3">
      <Segmented value={value} onChange={(v) => v !== value && go(v)}
        options={[{ value: 'library', label: <span className="flex items-center gap-1.5"><LayoutGrid className="size-4" />媒体</span> }, { value: 'files', label: <span className="flex items-center gap-1.5"><FolderOpen className="size-4" />文件</span> }]} />
      {extra && <div className="truncate text-sm text-muted">{extra}</div>}
    </div>
  )
}

export default function Library({ go }: PageProps) {
  const [cat, setCat] = useState('')
  const [kind, setKind] = useState('')
  const [q, setQ] = useState('')
  const [qi, setQi] = useState('')
  const [sort, setSort] = useState('')
  const [items, setItems] = useState<Item[]>([])
  const [total, setTotal] = useState(0)
  const [page, setPage] = useState(1)
  const [stats, setStats] = useState<any>(null)
  const [loading, setLoading] = useState(true)
  const [preview, setPreview] = useState<PreviewTarget | null>(null)
  const sentinel = useRef<HTMLDivElement>(null)

  const load = useCallback(async (p: number) => {
    setLoading(true)
    try {
      const r = await api(`/library/items?category=${cat}&kind=${kind}&q=${encodeURIComponent(q)}&sort=${sort}&page=${p}&size=${PAGE}`)
      setItems((prev) => (p === 1 ? r.items : [...prev, ...r.items])); setTotal(r.total); setPage(p)
    } finally { setLoading(false) }
  }, [cat, kind, q, sort])
  useEffect(() => { load(1) }, [load])
  const loadStats = () => api('/library/stats').then(setStats).catch(() => {})
  useEffect(() => { loadStats() }, [])
  useEvents((e) => { if (e.type === 'library_changed' || e.type === 'organized') { load(1); loadStats() } })
  useEffect(() => { const t = setTimeout(() => setQ(qi.trim()), 300); return () => clearTimeout(t) }, [qi])

  // infinite scroll
  useEffect(() => {
    const el = sentinel.current
    if (!el) return
    const io = new IntersectionObserver((es) => { if (es[0].isIntersecting && !loading && items.length < total) load(page + 1) }, { rootMargin: '600px' })
    io.observe(el)
    return () => io.disconnect()
  }, [items.length, total, loading, page, load])

  const statOf = (k: string) => stats?.categories.find((c: any) => c.category === k)
  const totalFiles = stats?.categories.reduce((a: number, c: any) => a + c.count, 0) || 0
  const totalBytes = stats?.categories.reduce((a: number, c: any) => a + c.size, 0) || 0
  const navList = items.filter((i) => ['video', 'audio', 'image'].includes(i.kind)).map((i) => ({ id: i.id, name: i.name, kind: i.kind }))
  const open = (i: Item) => ['video', 'audio', 'image', 'document', 'book', 'subtitle'].includes(i.kind) ? setPreview({ id: i.id, name: i.name, kind: i.kind }) : go('files', i.rel_path.split('/').slice(0, -1).join('/'))
  const title = (i: Item) => { const parts = i.rel_path.split('/'); return parts.length > 2 ? parts[parts.length - 2] : i.name.replace(/\.[^.]+$/, '') }

  return (
    <div>
      <LibraryTabs value="library" go={go} extra={stats ? `${totalFiles} 个文件 · ${fmtBytes(totalBytes)}` : undefined} />
      <div className="no-scrollbar -mx-3 mb-3 flex gap-2 overflow-x-auto px-3 sm:mx-0 sm:flex-wrap sm:px-0">
        <Chip active={!cat} onClick={() => setCat('')}>全部</Chip>
        {CATEGORIES.filter((c) => statOf(c.key) || cat === c.key).map((c) => (
          <Chip key={c.key} active={cat === c.key} onClick={() => setCat(cat === c.key ? '' : c.key)}>{c.label}<span className="ml-1 opacity-60">{statOf(c.key)?.count}</span></Chip>
        ))}
      </div>
      <div className="mb-4 flex gap-2">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted" />
          <input value={qi} onChange={(e) => setQi(e.target.value)} placeholder="搜索文件名或路径" className="h-10 w-full rounded-lg border border-line bg-surface pl-9 pr-9 text-[15px] outline-none focus:border-primary focus:ring-3 focus:ring-primary/15 sm:h-9 sm:text-sm" />
          {qi && <button onClick={() => setQi('')} className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-1 text-muted"><X className="size-4" /></button>}
        </div>
        <Menu items={KINDS.map((k) => ({ label: k.label, icon: kind === k.value ? <Check /> : <span className="inline-block size-4" />, onClick: () => setKind(k.value) }))}
          trigger={(o) => <button onClick={o} className={cn('flex h-10 items-center gap-1.5 rounded-lg border px-3 text-sm sm:h-9', kind ? 'border-primary bg-primary-soft text-primary' : 'border-line bg-surface text-muted')}><LayoutGrid className="size-4" /><span className="hidden sm:inline">{KINDS.find((k) => k.value === kind)?.label}</span></button>} />
        <Menu items={SORTS.map((s) => ({ label: s.label, icon: sort === s.value ? <Check /> : <span className="inline-block size-4" />, onClick: () => setSort(s.value) }))}
          trigger={(o) => <button onClick={o} className="flex h-10 items-center gap-1.5 rounded-lg border border-line bg-surface px-3 text-sm text-muted sm:h-9"><ArrowDownUp className="size-4" /><span className="hidden sm:inline">{SORTS.find((s) => s.value === sort)?.label}</span></button>} />
      </div>

      {loading && items.length === 0 ? <div className="flex justify-center py-20"><Spinner className="size-7" /></div> : items.length === 0 ? (
        <Empty icon={q || kind || cat ? <Search /> : <Clapperboard />} title={q || kind || cat ? '没有匹配的文件' : '媒体库还是空的'}>
          {!(q || kind || cat) && '下载完成的资源会自动整理到这里，也可以切换到「文件」视图上传。'}
        </Empty>
      ) : (
        <>
          <div className="grid grid-cols-2 gap-x-3 gap-y-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7">
            {items.map((i) => (
              <button key={i.id} onClick={() => open(i)} className="group text-left" title={i.rel_path}>
                <div className="relative overflow-hidden rounded-xl ring-1 ring-line transition group-hover:ring-2 group-hover:ring-primary/60 group-active:scale-[0.98]">
                  <Thumb id={i.id} kind={i.kind} className="aspect-[3/4] w-full" />
                  {i.kind === 'video' && i.duration && <span className="absolute bottom-1.5 right-1.5 rounded bg-black/70 px-1.5 py-0.5 text-[11px] font-medium text-white tabular-nums">{fmtDuration(i.duration)}</span>}
                  {i.kind === 'video' && <span className="absolute inset-0 flex items-center justify-center opacity-0 transition group-hover:opacity-100"><span className="flex size-12 items-center justify-center rounded-full bg-black/50 text-white backdrop-blur"><Film className="size-5" /></span></span>}
                  {i.height && i.height >= 2000 && <span className="absolute left-1.5 top-1.5 rounded bg-black/70 px-1.5 py-0.5 text-[10px] font-bold text-white">4K</span>}
                </div>
                <div className="mt-2 line-clamp-2 text-[13px] font-medium leading-snug">{title(i)}</div>
                <div className="mt-0.5 truncate text-xs text-muted">{catLabel(i.category)} · {fmtBytes(i.size)}</div>
              </button>
            ))}
          </div>
          <div ref={sentinel} className="flex h-16 items-center justify-center text-xs text-muted">{loading ? <Spinner /> : items.length >= total ? `共 ${total} 个文件` : ''}</div>
        </>
      )}
      <Preview target={preview} list={navList.filter((x) => preview && x.kind === preview.kind)} onClose={() => setPreview(null)} onNavigate={setPreview} />
    </div>
  )
}
