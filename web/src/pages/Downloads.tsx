import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowDown, ArrowUp, ChevronRight, CircleCheck, CircleX, Clock, Ellipsis, FileUp, Folder, FolderOpen, House, Info, Link2, Magnet, Pause, Play, Rss, Search, SlidersHorizontal, Trash2, Upload, Wand2, X } from 'lucide-react'
import { api, DirEntry, eta, fmtBytes, fmtDuration, fmtSpeed, Live, Task, timeAgo } from '../api'
import { useEvents } from '../ws'
import { Button, Checkbox, cn, Field, IconButton, Input, Menu, Modal, Progress, Select, Spinner, Switch, Textarea, toast, useDialogs, useLongPress } from '../ui'
import type { PageProps } from '../App'

const ACTIVE = ['queued', 'active', 'paused', 'seeding', 'error']
const DONE = ['complete', 'organized']
const STATUS: Record<string, string> = { queued: '排队中', active: '下载中', paused: '已暂停', seeding: '做种中', error: '失败' }
const LINK_RE = /^(magnet:|https?:\/\/|s?ftp:\/\/|thunder:\/\/|flashget:\/\/|qqdl:\/\/)/i
const DONE_PREVIEW = 8
type Row = Task & { _l?: Live }

export default function Downloads({ isAdmin, go, search }: PageProps) {
  const [tasks, setTasks] = useState<Task[]>([])
  const [live, setLive] = useState<Record<number, Live>>({})
  const [global, setGlobal] = useState<any>({})
  const [engine, setEngine] = useState(true)
  const [adv, setAdv] = useState<string | null>(null)
  const [detail, setDetail] = useState<Task | null>(null)
  const [selected, setSelected] = useState<number[]>([])
  const [loaded, setLoaded] = useState(false)
  const [dragging, setDragging] = useState(false)
  const [allDone, setAllDone] = useState(false)
  const [text, setText] = useState('')
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const dialogs = useDialogs()

  const load = useCallback(async () => {
    try {
      const r = await api('/tasks')
      setTasks(r.tasks); setEngine(r.engine); setGlobal(r.global)
      setLive(Object.fromEntries(r.live.map((l: Live) => [l.id, l])))
    } catch (e: any) { toast.error(e.message) } finally { setLoaded(true) }
  }, [])
  useEffect(() => { load() }, [load])
  useEffect(() => { const t = setInterval(load, 15000); return () => clearInterval(t) }, [load])

  useEvents((ev) => {
    if (ev.type === 'tasks') {
      setGlobal(ev.global)
      const m: Record<number, Live> = Object.fromEntries(ev.tasks.map((l: Live) => [l.id, l]))
      setLive((prev) => {
        // a task disappearing from the live set finished or failed -> refresh the list
        if (Object.keys(prev).some((id) => !m[+id])) setTimeout(load, 300)
        return m
      })
    } else if (ev.type === 'task_finished' || ev.type === 'organized') {
      load()
      if (ev.type === 'task_finished') toast.success('下载完成：' + ev.name)
    } else if (ev.type === 'notice') {
      ev.level === 'error' ? toast.error(ev.message) : toast.info(ev.message)
    }
  })

  // paste a link anywhere on the page -> it lands in the download box
  useEffect(() => {
    if (!isAdmin) return
    const f = (e: ClipboardEvent) => {
      const el = document.activeElement
      if (el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')) return
      const t = (e.clipboardData?.getData('text') || '').trim()
      if (t && LINK_RE.test(t)) { e.preventDefault(); setText(t); inputRef.current?.focus() }
    }
    window.addEventListener('paste', f)
    return () => window.removeEventListener('paste', f)
  }, [isAdmin])

  const rows: Row[] = useMemo(() => tasks.map((t) => {
    const l = live[t.id]
    return l ? { ...t, status: l.status, total: l.total, completed: l.completed, name: l.name || t.name, _l: l } : t
  }), [tasks, live])
  // running first, then paused, failed last; newest first inside each group
  const rank = (s: string) => ({ active: 0, seeding: 1, queued: 2, paused: 3, error: 4 } as Record<string, number>)[s] ?? 5
  const active = rows.filter((t) => ACTIVE.includes(t.status) || !DONE.includes(t.status)).sort((a, b) => rank(a.status) - rank(b.status) || b.id - a.id)
  const done = rows.filter((t) => DONE.includes(t.status)).sort((a, b) => (b.finished_at || '').localeCompare(a.finished_at || '') || b.id - a.id)

  const act = async (path: string) => { try { await api(path, { method: 'POST' }); load() } catch (e: any) { toast.error(e.message) } }
  const remove = async (ids: number[], finished: boolean) => {
    const r = await dialogs.confirmWithCheck({
      title: ids.length > 1 ? `删除 ${ids.length} 个任务？` : '删除这个任务？',
      body: finished ? '只删除下载记录，已整理到媒体库的文件会保留。' : undefined,
      check: finished ? '同时删除未整理的文件' : '同时删除已下载的部分文件', okText: '删除', danger: true,
    })
    if (!r.ok) return
    for (const id of ids) { try { await api(`/tasks/${id}?delete_files=${r.checked}`, { method: 'DELETE' }) } catch (e: any) { toast.error(`#${id}: ${e.message}`) } }
    setSelected([]); load()
  }
  const clearDone = async () => {
    if (!(await dialogs.confirm({ title: `清除 ${done.length} 条已完成记录？`, body: '只清除列表记录，文件仍保留在媒体库中。', okText: '清除' }))) return
    for (const t of done) { try { await api(`/tasks/${t.id}?delete_files=false`, { method: 'DELETE' }) } catch { /* ignore */ } }
    load()
  }
  const bulk = async (op: 'pause' | 'resume') => {
    for (const id of selected) { try { await api(`/tasks/${id}/${op}`, { method: 'POST' }) } catch { /* ignore */ } }
    setSelected([]); load()
  }
  const toggle = (id: number) => setSelected((s) => s.includes(id) ? s.filter((x) => x !== id) : [...s, id])
  const selecting = selected.length > 0

  const addTorrents = async (files: File[]) => {
    if (!files.length) return
    const fd = new FormData(); files.forEach((f) => fd.append('file', f, f.name))
    try { await api('/tasks/torrent', { form: fd }); toast.success(files.length > 1 ? `已开始下载 ${files.length} 个种子` : '已开始下载'); load() } catch (er: any) { toast.error(er.message) }
  }
  const onDrop = async (e: React.DragEvent) => {
    e.preventDefault(); setDragging(false)
    if (!isAdmin) return
    const files = [...e.dataTransfer.files].filter((f) => /\.(torrent|metalink|meta4)$/i.test(f.name))
    if (files.length) return addTorrents(files)
    const t = e.dataTransfer.getData('text')
    if (t) { setText(t.trim()); inputRef.current?.focus() }
  }

  const openTask = (t: Task) => t.organized_path ? go('files', parentIfFile(t.organized_path)) : go('files', '')
  const dl = Number(global.downloadSpeed || 0), ul = Number(global.uploadSpeed || 0)
  const doneShown = allDone ? done : done.slice(0, DONE_PREVIEW)
  const nothing = loaded && rows.length === 0

  return (
    <div onDragOver={(e) => { e.preventDefault(); setDragging(true) }} onDragLeave={(e) => { if (e.currentTarget === e.target) setDragging(false) }} onDrop={onDrop}
      className={cn('relative min-h-[60vh] mx-auto max-w-4xl', nothing && 'pt-[8vh]')}>
      {dragging && isAdmin && (
        <div className="pointer-events-none absolute inset-0 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-primary bg-primary-soft/80 backdrop-blur-sm">
          <div className="text-center text-primary"><Upload className="mx-auto mb-2 size-8" /><div className="font-medium">松开即开始下载</div></div>
        </div>
      )}

      {nothing && <h1 className="mb-5 text-center text-2xl font-semibold tracking-tight sm:text-3xl">想下载点什么？</h1>}

      {!engine && <div className="mb-4 rounded-xl border border-danger/30 bg-danger/8 px-4 py-3 text-sm">下载引擎 aria2 没有运行，暂时无法下载{isAdmin ? <>。<a className="cursor-pointer font-medium text-primary" onClick={() => go('settings', 'download')}>查看原因</a></> : '，请联系管理员'}</div>}

      {isAdmin ? (
        <AddBox inputRef={inputRef} text={text} setText={setText} big={nothing}
          onAdded={load} onTorrents={addTorrents} onSearch={search} onAdvanced={() => setAdv(text)} />
      ) : nothing && <p className="text-center text-sm text-muted">还没有下载任务。只读账号不能添加下载。</p>}

      {nothing && isAdmin && (
        <p className="mt-6 text-center text-sm leading-relaxed text-muted">
          支持 HTTP / FTP / 磁力 / 种子 / 迅雷链接，可一次粘贴多行。<br className="hidden sm:block" />
          不知道链接？直接输入片名回车，从网络资源中搜索。下载完成后会自动整理进 <a className="cursor-pointer text-primary" onClick={() => go('library')}>媒体库</a>。
        </p>
      )}

      {!loaded && <div className="flex justify-center py-20"><Spinner className="size-7" /></div>}

      {active.length > 0 && (
        <section className="mt-6">
          <SectionHead title="正在下载" count={active.length}
            info={(dl > 0 || ul > 0) && <span className="inline-flex items-center gap-3 tabular-nums">
              <span className="inline-flex items-center gap-1 font-medium text-fg"><ArrowDown className="size-3.5 text-primary" />{fmtSpeed(dl)}</span>
              {ul > 0 && <span className="inline-flex items-center gap-1"><ArrowUp className="size-3.5 text-success" />{fmtSpeed(ul)}</span>}
            </span>}
            actions={isAdmin && active.length > 1 && <>
              {active.some((t) => ['paused', 'error'].includes(t.status)) && <Button size="sm" variant="ghost" icon={<Play className="size-4" />} onClick={() => act('/tasks/resume-all')}>全部开始</Button>}
              {active.some((t) => ['active', 'queued'].includes(t.status)) && <Button size="sm" variant="ghost" icon={<Pause className="size-4" />} onClick={() => act('/tasks/pause-all')}>全部暂停</Button>}
            </>} />
          <ul className="space-y-2">
            {active.map((t) => <ActiveRow key={t.id} t={t} isAdmin={isAdmin} selected={selected.includes(t.id)} selecting={selecting} onSelect={() => toggle(t.id)}
              onAct={act} onRemove={() => remove([t.id], false)} onInfo={() => setDetail(t)} />)}
          </ul>
        </section>
      )}

      {done.length > 0 && (
        <section className="mt-8">
          <SectionHead title="已完成" count={done.length}
            actions={isAdmin && <Button size="sm" variant="ghost" className="text-muted" onClick={clearDone}>清除记录</Button>} />
          <ul className="divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface">
            {doneShown.map((t) => <DoneRow key={t.id} t={t} isAdmin={isAdmin} selected={selected.includes(t.id)} selecting={selecting} onSelect={() => toggle(t.id)}
              onAct={act} onOpen={() => openTask(t)} onRemove={() => remove([t.id], true)} onInfo={() => setDetail(t)} />)}
          </ul>
          {done.length > DONE_PREVIEW && (
            <button onClick={() => setAllDone(!allDone)} className="mt-2 w-full rounded-lg py-2 text-sm text-muted hover:bg-surface-2 hover:text-fg">
              {allDone ? '收起' : `显示全部 ${done.length} 条`}
            </button>
          )}
        </section>
      )}

      {loaded && isAdmin && !nothing && (
        <div className="mt-10 flex justify-center">
          <button onClick={() => go('rss')} className="inline-flex items-center gap-1.5 text-xs text-muted hover:text-fg"><Rss className="size-3.5" />想让新剧集自动下载？设置 RSS 订阅</button>
        </div>
      )}

      {selecting && (
        <div className="fixed inset-x-3 bottom-[calc(1rem+env(safe-area-inset-bottom))] z-40 mx-auto flex max-w-md items-center gap-1 rounded-2xl border border-line bg-surface p-1.5 shadow-2xl md:bottom-6">
          <IconButton label="取消选择" icon={<X className="size-5" />} onClick={() => setSelected([])} />
          <span className="flex-1 text-sm font-medium">已选 {selected.length} 项</span>
          <Button size="sm" variant="ghost" icon={<Play className="size-4" />} onClick={() => bulk('resume')}>开始</Button>
          <Button size="sm" variant="ghost" icon={<Pause className="size-4" />} onClick={() => bulk('pause')}>暂停</Button>
          <Button size="sm" variant="ghost" className="text-danger" icon={<Trash2 className="size-4" />} onClick={() => remove(selected, selected.every((id) => done.some((t) => t.id === id)))}>删除</Button>
        </div>
      )}

      <AddModal open={adv !== null} initial={adv || ''} onClose={(added) => { setAdv(null); if (added) { setText(''); load() } }} />
      <TaskDetail task={detail} onClose={() => setDetail(null)} isAdmin={isAdmin} />
    </div>
  )
}

/** The one big box: paste links to download, or type words to search. */
function AddBox({ inputRef, text, setText, big, onAdded, onTorrents, onSearch, onAdvanced }: {
  inputRef: React.RefObject<HTMLTextAreaElement | null>; text: string; setText: (s: string) => void; big: boolean
  onAdded: () => void; onTorrents: (f: File[]) => void; onSearch?: (q: string) => void; onAdvanced: () => void
}) {
  const [busy, setBusy] = useState(false)
  const fileRef = useRef<HTMLInputElement>(null)
  const lines = text.split('\n').map((s) => s.trim()).filter(Boolean)
  const isLink = lines.length > 0 && lines.every((l) => LINK_RE.test(l))
  const isSearch = lines.length > 0 && !isLink && lines.length === 1
  const rows = Math.min(6, Math.max(1, text.split('\n').length))

  const submit = async () => {
    if (!lines.length || busy) return
    if (!isLink) { if (isSearch && onSearch) onSearch(lines[0]); else toast.error('有些行不是有效的下载链接'); return }
    setBusy(true)
    try {
      const r = await api('/tasks', { body: { uris: [text] } })
      r.errors.forEach((e: any) => toast.error(e.uri.slice(0, 60) + '：' + e.message))
      if (r.added.length) { toast.success(r.added.length > 1 ? `已开始下载 ${r.added.length} 个任务` : '已开始下载'); setText('') }
      onAdded()
    } catch (e: any) { toast.error(e.message) } finally { setBusy(false) }
  }

  return (
    <form onSubmit={(e) => { e.preventDefault(); submit() }}
      className={cn('rounded-2xl border bg-surface shadow-sm transition focus-within:border-primary focus-within:ring-4 focus-within:ring-primary/10', big ? 'border-line p-2.5 sm:p-3' : 'border-line p-2')}>
      <div className="flex items-start gap-2">
        <span className="hidden pl-2 pt-[11px] text-muted sm:block">{isSearch ? <Search className="size-5" /> : <Link2 className="size-5" />}</span>
        <textarea ref={inputRef} value={text} rows={rows} autoFocus={big}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); submit() } }}
          placeholder="粘贴下载链接 / 磁力链接，或输入片名搜索"
          aria-label="下载链接或搜索关键词"
          className={cn('min-w-0 flex-1 resize-none bg-transparent px-2 py-2.5 outline-none placeholder:text-muted/80', lines.length > 1 || isLink ? 'font-mono text-[13px] leading-6' : 'text-[15px] leading-6', big && 'sm:text-base')} />
        <Button type="submit" variant="primary" size="lg" loading={busy} disabled={!lines.length} className="shrink-0 px-4 sm:px-6"
          icon={isSearch ? <Search className="size-4" /> : <ArrowDown className="size-4" />}>
          {isSearch ? '搜索' : lines.length > 1 ? `下载 ${lines.length} 个` : '下载'}
        </Button>
      </div>
      <div className="flex flex-wrap items-center gap-x-1 px-1 pt-1 text-[13px] text-muted">
        <input ref={fileRef} type="file" multiple accept=".torrent,.metalink,.meta4" hidden onChange={(e) => { onTorrents(Array.from(e.target.files || [])); e.target.value = '' }} />
        <button type="button" onClick={() => fileRef.current?.click()} className="inline-flex h-8 items-center gap-1.5 rounded-lg px-2 hover:bg-surface-2 hover:text-fg"><FileUp className="size-4" />打开种子文件</button>
        <button type="button" onClick={onAdvanced} className="inline-flex h-8 items-center gap-1.5 rounded-lg px-2 hover:bg-surface-2 hover:text-fg"><SlidersHorizontal className="size-4" />更多选项</button>
        {lines.length > 0 && <span className="ml-auto hidden px-2 text-xs sm:inline">回车{isSearch ? '搜索' : '开始下载'} · Shift+回车换行</span>}
      </div>
    </form>
  )
}

function SectionHead({ title, count, info, actions }: { title: string; count: number; info?: React.ReactNode; actions?: React.ReactNode }) {
  return (
    <div className="mb-2 flex min-h-8 items-center gap-3">
      <h2 className="text-[15px] font-semibold">{title} <span className="ml-0.5 text-sm font-normal text-muted">{count}</span></h2>
      {info && <div className="text-sm text-muted">{info}</div>}
      <div className="ml-auto flex items-center">{actions}</div>
    </div>
  )
}

function parentIfFile(p: string) {
  const last = p.split('/').pop() || ''
  return /\.[A-Za-z0-9]{2,5}$/.test(last) ? p.split('/').slice(0, -1).join('/') : p
}

function KindIcon({ kind }: { kind: string }) {
  const c = 'size-5'
  if (kind === 'magnet' || kind === 'torrent') return <Magnet className={c} />
  if (kind === 'metalink') return <Link2 className={c} />
  return <ArrowDown className={c} />
}

type RowProps = { t: Row; isAdmin: boolean; selected: boolean; selecting: boolean; onSelect: () => void; onAct: (p: string) => void; onRemove: () => void; onInfo: () => void }

function ActiveRow({ t, isAdmin, selected, selecting, onSelect, onAct, onRemove, onInfo }: RowProps) {
  const pct = t.total > 0 ? (t.completed / t.total) * 100 : 0
  const l = t._l
  const running = ['active', 'queued', 'seeding'].includes(t.status)
  const failed = t.status === 'error'
  const longPress = useLongPress(() => isAdmin && onSelect())
  const items = [
    { label: '详情与文件选择', icon: <Info />, onClick: onInfo },
    { label: '多选', icon: <CircleCheck />, onClick: onSelect, hidden: !isAdmin },
    { label: '删除', icon: <Trash2 />, onClick: onRemove, danger: true, hidden: !isAdmin, divider: true },
  ]
  return (
    <li {...longPress} onClick={selecting ? onSelect : undefined}
      className={cn('group rounded-xl border bg-surface p-3 transition-colors sm:px-4', selected ? 'border-primary ring-2 ring-primary/20' : failed ? 'border-danger/30' : 'border-line', selecting && 'cursor-pointer')}>
      <div className="flex items-center gap-3">
        <div className={cn('relative flex size-10 shrink-0 items-center justify-center rounded-lg', failed ? 'bg-danger/12 text-danger' : 'bg-primary-soft text-primary')}>
          {failed ? <CircleX className="size-5" /> : <KindIcon kind={t.kind} />}
          {isAdmin && (
            <div onClick={(e) => e.stopPropagation()} className={cn('absolute inset-0 hidden items-center justify-center rounded-lg bg-surface sm:flex', selecting || selected ? 'opacity-100' : 'opacity-0 group-hover:opacity-100')}>
              <Checkbox checked={selected} onChange={onSelect} />
            </div>
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[14px] font-medium" title={t.name || t.source}>{t.name || t.source}</div>
          <div className="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted tabular-nums">
            {t.status === 'active' && l ? <>
              <span className="inline-flex items-center gap-0.5 font-medium text-fg"><ArrowDown className="size-3" />{fmtSpeed(l.speed)}</span>
              <span className="inline-flex items-center gap-0.5"><Clock className="size-3" />剩余 {fmtDuration(eta(t.total, t.completed, l.speed))}</span>
            </> : <span className={cn(failed && 'text-danger', t.status === 'paused' && 'text-warning')}>{STATUS[t.status] || t.status}</span>}
            <span>{fmtBytes(t.completed)} / {t.total ? fmtBytes(t.total) : '?'}</span>
            {l && t.status === 'active' && l.connections > 0 && <span className="hidden sm:inline">{l.connections} 个连接</span>}
          </div>
        </div>
        <div className="flex shrink-0 items-center" onClick={(e) => e.stopPropagation()}>
          <span className="mr-1 hidden w-12 text-right text-sm font-medium tabular-nums sm:block">{pct.toFixed(0)}%</span>
          {isAdmin && running && <IconButton label="暂停" icon={<Pause className="size-4" />} onClick={() => onAct(`/tasks/${t.id}/pause`)} />}
          {isAdmin && t.status === 'paused' && <IconButton label="继续" className="text-primary" icon={<Play className="size-4" />} onClick={() => onAct(`/tasks/${t.id}/resume`)} />}
          {isAdmin && failed && <Button size="sm" variant="soft" onClick={() => onAct(`/tasks/${t.id}/resume`)}>重试</Button>}
          <Menu items={items} trigger={(open) => <IconButton label="更多" icon={<Ellipsis className="size-4" />} onClick={open} />} />
        </div>
      </div>
      <Progress className="mt-2.5" value={pct} tone={failed ? 'danger' : t.status === 'paused' ? 'muted' : 'primary'} active={t.status === 'active'} />
      {t.error && <div className="mt-2 text-xs text-danger break-all">{t.error}</div>}
    </li>
  )
}

function DoneRow({ t, isAdmin, selected, selecting, onSelect, onAct, onOpen, onRemove, onInfo }: RowProps & { onOpen: () => void }) {
  const organized = !!t.organized_path
  const longPress = useLongPress(() => isAdmin && onSelect())
  const items = [
    { label: '在媒体库中查看', icon: <FolderOpen />, onClick: onOpen },
    { label: '整理到媒体库', icon: <Wand2 />, onClick: () => onAct(`/tasks/${t.id}/organize`), hidden: !isAdmin || organized },
    { label: '详情', icon: <Info />, onClick: onInfo },
    { label: '多选', icon: <CircleCheck />, onClick: onSelect, hidden: !isAdmin },
    { label: '删除', icon: <Trash2 />, onClick: onRemove, danger: true, hidden: !isAdmin, divider: true },
  ]
  return (
    <li {...longPress} onClick={selecting ? onSelect : onOpen}
      className={cn('group flex cursor-pointer items-center gap-3 px-3 py-2.5 transition-colors sm:px-4', selected ? 'bg-primary-soft' : 'hover:bg-surface-2/60')}>
      <div className="relative flex size-8 shrink-0 items-center justify-center rounded-full bg-success/12 text-success">
        <CircleCheck className="size-[18px]" />
        {isAdmin && (
          <div onClick={(e) => { e.stopPropagation() }} className={cn('absolute inset-0 hidden items-center justify-center rounded-full bg-surface sm:flex', selecting || selected ? 'opacity-100' : 'opacity-0 group-hover:opacity-100')}>
            <Checkbox checked={selected} onChange={onSelect} />
          </div>
        )}
      </div>
      <div className="min-w-0 flex-1">
        <div className="truncate text-[14px]" title={t.name || t.source}>{t.name || t.source}</div>
        <div className="mt-0.5 truncate text-xs text-muted">
          {fmtBytes(t.total)} · {timeAgo(t.finished_at || t.created_at)} · {organized ? <span title={t.organized_path!}>已整理到 {t.organized_path!.split('/').slice(0, 2).join('/')}</span> : <span className="text-warning">未整理</span>}
        </div>
      </div>
      <div className="flex shrink-0 items-center" onClick={(e) => e.stopPropagation()}>
        {organized
          ? <Button size="sm" variant="soft" icon={<FolderOpen className="size-4" />} onClick={onOpen}>打开</Button>
          : isAdmin && <Button size="sm" variant="soft" icon={<Wand2 className="size-4" />} onClick={() => onAct(`/tasks/${t.id}/organize`)}>整理</Button>}
        <Menu items={items} trigger={(open) => <IconButton label="更多" icon={<Ellipsis className="size-4" />} onClick={open} />} />
      </div>
    </li>
  )
}

function AddModal({ open, initial, onClose }: { open: boolean; initial: string; onClose: (added?: boolean) => void }) {
  const [text, setText] = useState('')
  const [files, setFiles] = useState<File[]>([])
  const [busy, setBusy] = useState(false)
  const [adv, setAdv] = useState(false)
  const [o, setO] = useState({ split: '', limit: '', out: '', headers: '', auto: true, paused: false, proxy: '', dir: '' })
  const [picking, setPicking] = useState(false)
  const [proxies, setProxies] = useState<{ name: string; url: string }[]>([])
  useEffect(() => { if (open) api<{ name: string; url: string }[]>('/proxies').then(setProxies).catch(() => {}) }, [open])
  const fileRef = useRef<HTMLInputElement>(null)
  useEffect(() => { if (open) { setText(initial); setFiles([]) } }, [open, initial])
  const lines = text.split('\n').map((s) => s.trim()).filter(Boolean)

  const submit = async () => {
    const options: any = { headers: o.headers.split('\n').map((s) => s.trim()).filter(Boolean), paused: o.paused }
    if (o.split) options.split = +o.split
    if (o.out) options.out = o.out
    if (o.limit) options.max_download_limit = o.limit
    if (o.proxy) options.proxy = o.proxy
    if (o.dir.trim()) options.save_dir = o.dir.trim()
    setBusy(true)
    try {
      let n = 0
      if (lines.length) {
        const r = await api('/tasks', { body: { uris: [text], options, auto_organize: o.auto } })
        n += r.added.length
        r.errors.forEach((e: any) => toast.error(e.uri.slice(0, 60) + '：' + e.message))
      }
      if (files.length) {
        const fd = new FormData()
        files.forEach((f) => fd.append('file', f, f.name))
        fd.append('options', JSON.stringify(options)); fd.append('auto_organize', String(o.auto))
        n += (await api('/tasks/torrent', { form: fd })).added.length
      }
      if (n) toast.success(n > 1 ? `已开始下载 ${n} 个任务` : '已开始下载')
      onClose(n > 0)
    } catch (e: any) { toast.error(e.message) } finally { setBusy(false) }
  }

  return (
    <Modal open={open} onClose={() => onClose()} title="下载选项" size="lg"
      footer={<><Button onClick={() => onClose()}>取消</Button><Button variant="primary" loading={busy} disabled={!lines.length && !files.length} onClick={submit}>开始下载{lines.length + files.length > 1 ? `（${lines.length + files.length}）` : ''}</Button></>}>
      <Textarea rows={5} value={text} onChange={(e) => setText(e.target.value)} autoFocus className="font-mono text-[13px]"
        placeholder={'粘贴链接，每行一个\nHTTP / HTTPS / FTP / SFTP / 磁力 / 种子 URL / Metalink / thunder://'} />
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <input ref={fileRef} type="file" multiple accept=".torrent,.metalink,.meta4" hidden onChange={(e) => { setFiles((x) => [...x, ...Array.from(e.target.files || [])]); e.target.value = '' }} />
        <Button size="sm" icon={<FileUp className="size-4" />} onClick={() => fileRef.current?.click()}>选择种子文件</Button>
        {files.map((f, i) => (
          <span key={i} className="inline-flex h-8 items-center gap-1 rounded-lg bg-surface-2 pl-2.5 pr-1 text-xs">
            <Magnet className="size-3.5 text-muted" /><span className="max-w-48 truncate">{f.name}</span>
            <button onClick={() => setFiles(files.filter((_, j) => j !== i))} className="rounded p-1 text-muted hover:text-fg"><X className="size-3.5" /></button>
          </span>
        ))}
      </div>
      <Field label="保存到" className="mt-4" hint={o.dir.trim() ? '下载完成后原样放入媒体库的这个目录，不再自动分类' : '留空则按类型和名称自动归档'}>
        <div className="flex gap-2">
          <Input className="flex-1 font-mono text-xs" placeholder="自动（如 Movies/合集）" value={o.dir} onChange={(e) => setO({ ...o, dir: e.target.value })} />
          <Button icon={<FolderOpen className="size-4" />} onClick={() => setPicking(true)}>选择</Button>
        </div>
      </Field>
      <div className="mt-3 divide-y divide-line rounded-xl border border-line px-3">
        {!o.dir.trim() && <Switch checked={o.auto} onChange={(v) => setO({ ...o, auto: v })} label="完成后自动整理到媒体库" hint="按类型和名称归档，例如 电影/片名 (年份)/" />}
        <Switch checked={o.paused} onChange={(v) => setO({ ...o, paused: v })} label="先不开始" hint="添加后暂停，可在「详情」里只勾选需要的 BT 文件再开始" />
      </div>
      <button onClick={() => setAdv(!adv)} className="mt-3 text-sm text-primary">{adv ? '收起' : '限速、连接数、代理、请求头…'}</button>
      {adv && (
        <div className="mt-3 grid gap-3 sm:grid-cols-3">
          <Field label="分片连接数"><Input inputMode="numeric" placeholder="默认 16" value={o.split} onChange={(e) => setO({ ...o, split: e.target.value.replace(/\D/g, '') })} /></Field>
          <Field label="限速"><Input placeholder="如 2M" value={o.limit} onChange={(e) => setO({ ...o, limit: e.target.value })} /></Field>
          <Field label="保存文件名"><Input placeholder="自动" value={o.out} onChange={(e) => setO({ ...o, out: e.target.value })} /></Field>
          <Field label="代理" className="sm:col-span-3" hint="仅 HTTP 代理可用于下载">
            <Select value={o.proxy} onChange={(e) => setO({ ...o, proxy: e.target.value })} options={[
              { value: '', label: '按分流规则' }, { value: 'direct', label: '直连（不走代理）' },
              ...proxies.filter((p) => /^(https?|ftp):\/\//i.test(p.url)).map((p) => ({ value: p.name, label: `${p.name} · ${p.url}` })),
            ]} />
          </Field>
          <Field label="请求头" className="sm:col-span-3" hint="每行一个，如 Cookie: a=b、Referer: https://…"><Textarea rows={2} value={o.headers} onChange={(e) => setO({ ...o, headers: e.target.value })} /></Field>
        </div>
      )}
      <DirPicker open={picking} initial={o.dir.trim()} onClose={(d) => { setPicking(false); if (d !== undefined) setO((x) => ({ ...x, dir: d })) }} />
    </Modal>
  )
}

/** Browse library folders and pick one (or create a new one). */
function DirPicker({ open, initial, onClose }: { open: boolean; initial: string; onClose: (dir?: string) => void }) {
  const [path, setPath] = useState('')
  const [dirs, setDirs] = useState<DirEntry[] | null>(null)
  const dialogs = useDialogs()
  useEffect(() => { if (open) setPath(initial.replace(/^\/+|\/+$/g, '')) }, [open, initial])
  useEffect(() => {
    if (!open) return
    setDirs(null)
    api(`/fs/list?path=${encodeURIComponent(path)}`)
      .then((r) => setDirs(r.entries.filter((e: DirEntry) => e.is_dir).sort((a: DirEntry, b: DirEntry) => a.name.localeCompare(b.name))))
      .catch(() => { if (path) setPath(path.split('/').slice(0, -1).join('/')); else setDirs([]) })
  }, [open, path])
  const parts = path ? path.split('/') : []
  const mkdir = async () => {
    const v = (await dialogs.prompt({ title: '新建文件夹', placeholder: '文件夹名称', okText: '创建' }))?.trim()
    if (!v) return
    const p = (path ? path + '/' : '') + v
    try { await api('/fs/mkdir', { body: { path: p } }); setPath(p) } catch (e: any) { toast.error(e.message) }
  }
  return (
    <Modal open={open} onClose={() => onClose()} title="选择保存目录"
      footer={<><Button className="mr-auto" onClick={mkdir}>新建文件夹</Button><Button onClick={() => onClose()}>取消</Button><Button variant="primary" onClick={() => onClose(path)}>保存到这里</Button></>}>
      <div className="mb-2 flex flex-wrap items-center gap-0.5 text-sm">
        <button onClick={() => setPath('')} className="inline-flex items-center gap-1 rounded px-1.5 py-1 hover:bg-surface-2"><House className="size-4" />媒体库</button>
        {parts.map((p, i) => <span key={i} className="inline-flex items-center"><ChevronRight className="size-3.5 text-muted" />
          <button onClick={() => setPath(parts.slice(0, i + 1).join('/'))} className="rounded px-1.5 py-1 hover:bg-surface-2">{p}</button></span>)}
      </div>
      <ul className="max-h-80 min-h-40 divide-y divide-line overflow-y-auto rounded-xl border border-line">
        {dirs === null && <li className="flex justify-center py-6"><Spinner /></li>}
        {dirs?.length === 0 && <li className="py-6 text-center text-sm text-muted">没有子文件夹</li>}
        {dirs?.map((d) => (
          <li key={d.path}><button onClick={() => setPath(d.path)} className="flex w-full items-center gap-2 px-3 py-2.5 text-left text-sm hover:bg-surface-2">
            <Folder className="size-4 shrink-0 text-primary" /><span className="min-w-0 flex-1 truncate">{d.name}</span><ChevronRight className="size-4 text-muted" />
          </button></li>
        ))}
      </ul>
    </Modal>
  )
}

function TaskDetail({ task, onClose, isAdmin }: { task: Task | null; onClose: () => void; isAdmin: boolean }) {
  const [files, setFiles] = useState<any[] | null>(null)
  const [peers, setPeers] = useState<any>(null)
  const [sel, setSel] = useState<string[]>([])
  useEffect(() => {
    if (!task) return
    setFiles(null); setPeers(null)
    if (task.gid && !['complete', 'organized'].includes(task.status)) {
      api(`/tasks/${task.id}/files`).then((f) => { setFiles(f); setSel(f.filter((x: any) => x.selected === 'true').map((x: any) => x.index)) }).catch(() => setFiles([]))
      api(`/tasks/${task.id}/peers`).then(setPeers).catch(() => {})
    } else setFiles([])
  }, [task])
  const save = async () => {
    try { await api(`/tasks/${task!.id}/files`, { method: 'PUT', body: { select: sel.join(',') } }); toast.success('已更新文件选择') } catch (e: any) { toast.error(e.message) }
  }
  const rows: [string, React.ReactNode][] = task ? [
    ['来源', <span className="font-mono text-xs break-all">{task.source}</span>],
    ['类型', task.kind],
    ['添加时间', new Date(task.created_at).toLocaleString()],
    ['完成时间', task.finished_at ? new Date(task.finished_at).toLocaleString() : '-'],
    ['保存目录', (() => { try { return JSON.parse(task.options).save_dir || '自动' } catch { return '自动' } })()],
    ['整理位置', task.organized_path || '-'],
    ['连接 / 做种', peers ? `${peers.status.connections ?? '-'} / ${peers.status.numSeeders ?? '-'}` : '-'],
  ] : []
  return (
    <Modal open={!!task} onClose={onClose} title={task?.name || '任务详情'} size="lg">
      <dl className="divide-y divide-line rounded-xl border border-line text-sm">
        {rows.map(([k, v]) => <div key={k} className="flex gap-3 px-3 py-2.5"><dt className="w-20 shrink-0 text-muted">{k}</dt><dd className="min-w-0 flex-1">{v}</dd></div>)}
      </dl>
      {files === null && <div className="flex justify-center py-6"><Spinner /></div>}
      {files && files.length > 0 && <>
        <div className="mb-2 mt-5 flex items-center justify-between">
          <h3 className="font-medium">文件 <span className="text-muted">{files.length}</span></h3>
          {isAdmin && files.length > 1 && <Button size="sm" variant="primary" onClick={save} disabled={!sel.length}>仅下载所选（{sel.length}）</Button>}
        </div>
        <ul className="divide-y divide-line rounded-xl border border-line">
          {files.map((f: any) => {
            const pct = Number(f.length) ? (Number(f.completedLength) * 100) / Number(f.length) : 0
            return (
              <li key={f.index} className="flex items-center gap-3 px-3 py-2.5">
                {isAdmin && files.length > 1 && <Checkbox checked={sel.includes(f.index)} onChange={(v) => setSel(v ? [...sel, f.index] : sel.filter((x) => x !== f.index))} />}
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px]" title={f.path}>{f.path.split('/').slice(-1)[0]}</div>
                  <Progress value={pct} className="mt-1.5 h-1" />
                </div>
                <span className="shrink-0 text-xs text-muted tabular-nums">{fmtBytes(Number(f.length))}</span>
              </li>
            )
          })}
        </ul>
      </>}
    </Modal>
  )
}