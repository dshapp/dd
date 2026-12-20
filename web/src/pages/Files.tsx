import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowDownUp, Check, ChevronRight, Copy, Download, Ellipsis, Eye, FolderInput, FolderOpen, FolderPlus, House, LayoutGrid, List, Pencil, RefreshCw, Tags, Trash2, Upload, Wand2, X } from 'lucide-react'
import { api, auth, CATEGORIES, copyText, DirEntry, encodePath, fmtBytes, timeAgo, withToken } from '../api'
import { Button, Checkbox, cn, Empty, Field, IconButton, Input, Menu, Modal, Select, Spinner, toast, useDialogs, useLongPress, usePersisted } from '../ui'
import Preview, { PreviewTarget } from '../components/Preview'
import { FileIcon, Thumb } from '../components/FileIcon'
import { useEvents } from '../ws'
import type { PageProps } from '../App'
import { LibraryTabs } from './Library'

type SortKey = 'name' | 'size' | 'mtime'

export default function Files({ isAdmin, go, arg }: PageProps) {
  const path = arg || ''
  const [entries, setEntries] = useState<DirEntry[]>([])
  const [loading, setLoading] = useState(true)
  const [view, setView] = usePersisted<'list' | 'grid'>('reshub_view', 'list')
  const [sort, setSort] = usePersisted<SortKey>('reshub_file_sort', 'name')
  const [preview, setPreview] = useState<PreviewTarget | null>(null)
  const [selected, setSelected] = useState<string[]>([])
  const [reclass, setReclass] = useState<DirEntry | null>(null)
  const [upload, setUpload] = useState<{ done: number; total: number } | null>(null)
  const [dragging, setDragging] = useState(false)
  const fileRef = useRef<HTMLInputElement>(null)
  const dirRef = useRef<HTMLInputElement>(null)
  const dialogs = useDialogs()

  const load = useCallback(async () => {
    setLoading(true)
    try { setEntries((await api(`/fs/list?path=${encodeURIComponent(path)}`)).entries) } catch (e: any) { toast.error(e.message); setEntries([]) } finally { setLoading(false) }
  }, [path])
  useEffect(() => { load(); setSelected([]) }, [load])
  useEvents((ev) => { if (ev.type === 'library_changed') load() })

  const sorted = useMemo(() => {
    const e = [...entries]
    const by = { name: () => 0, size: (a: DirEntry, b: DirEntry) => b.size - a.size, mtime: (a: DirEntry, b: DirEntry) => b.mtime - a.mtime }[sort]
    return e.sort((a, b) => (b.is_dir ? 1 : 0) - (a.is_dir ? 1 : 0) || by(a, b))
  }, [entries, sort])
  const media = sorted.filter((e) => !e.is_dir && e.id && ['image', 'video', 'audio'].includes(e.kind)).map((e) => ({ id: e.id!, name: e.name, kind: e.kind }))
  const navList = preview ? media.filter((p) => (preview.kind === 'video') === (p.kind === 'video')) : []

  const open = (e: DirEntry) => {
    if (selected.length) return toggle(e.path)
    if (e.is_dir) go('files', e.path)
    else if (e.id) setPreview({ id: e.id, name: e.name, kind: e.kind })
  }
  const toggle = (p: string) => setSelected((s) => s.includes(p) ? s.filter((x) => x !== p) : [...s, p])
  const join = (n: string) => (path ? path + '/' : '') + n

  const del = async (paths: string[]) => {
    if (!(await dialogs.confirm({ title: `删除 ${paths.length > 1 ? paths.length + ' 项' : '“' + paths[0].split('/').pop() + '”'}？`, body: '文件将被永久删除，无法恢复。', okText: '删除', danger: true }))) return
    try { await api('/fs/delete', { body: { paths } }); setSelected([]); toast.success('已删除'); load() } catch (e: any) { toast.error(e.message) }
  }
  const rename = async (e: DirEntry) => {
    const v = await dialogs.prompt({ title: '重命名', initial: e.name, okText: '保存' })
    if (!v || v === e.name) return
    try { await api('/fs/rename', { body: { from: e.path, to: join(v.trim()) } }); load() } catch (er: any) { toast.error(er.message) }
  }
  const move = async (paths: string[]) => {
    const v = await dialogs.prompt({ title: '移动到', initial: path, placeholder: '媒体库内的目录，如 Movies/合集', okText: '移动' })
    if (v === null) return
    for (const p of paths) {
      try { await api('/fs/rename', { body: { from: p, to: (v.trim().replace(/\/$/, '') ? v.trim().replace(/\/$/, '') + '/' : '') + p.split('/').pop() } }) } catch (er: any) { toast.error(er.message) }
    }
    setSelected([]); load()
  }
  const mkdir = async () => {
    const v = await dialogs.prompt({ title: '新建文件夹', placeholder: '文件夹名称', okText: '创建' })
    if (!v?.trim()) return
    try { await api('/fs/mkdir', { body: { path: join(v.trim()) } }); load() } catch (e: any) { toast.error(e.message) }
  }
  const copyLink = async (e: DirEntry) => {
    const t = (await api('/auth/media-token')).token
    if (await copyText(location.origin + withToken(`/files/${encodePath(e.path)}${e.is_dir ? '/' : ''}`, t))) toast.success('直链已复制（24 小时有效）')
  }
  const organizeIncoming = async () => {
    try { const r = await api('/organize/run', { method: 'POST' }); toast.success(r.organized.length ? `已整理 ${r.organized.length} 项` : '下载目录中没有待整理的内容') } catch (e: any) { toast.error(e.message) }
  }

  const doUpload = async (files: File[]) => {
    if (!files.length) return
    // upload in batches so progress is visible and one huge request is avoided
    setUpload({ done: 0, total: files.length })
    let done = 0
    for (let i = 0; i < files.length; i += 5) {
      const fd = new FormData()
      files.slice(i, i + 5).forEach((f) => fd.append('file', f, (f as any).webkitRelativePath || (f as any)._rel || f.name))
      try {
        const r = await fetch(`/api/fs/upload?path=${encodeURIComponent(path)}`, { method: 'POST', body: fd, headers: { Authorization: 'Bearer ' + auth.token } })
        if (!r.ok) throw new Error((await r.json()).message)
      } catch (e: any) { toast.error(e.message); break }
      done = Math.min(files.length, i + 5); setUpload({ done, total: files.length })
    }
    setUpload(null)
    if (done) toast.success(`已上传 ${done} 个文件`)
    load()
  }
  const onDrop = async (e: React.DragEvent) => {
    e.preventDefault(); setDragging(false)
    if (!isAdmin) return
    const items = [...e.dataTransfer.items].map((i) => (i as any).webkitGetAsEntry?.()).filter(Boolean)
    const out: File[] = []
    const walk = async (en: any, prefix: string): Promise<void> => {
      if (en.isFile) await new Promise<void>((r) => en.file((f: File) => { (f as any)._rel = prefix + f.name; out.push(f); r() }, () => r()))
      else if (en.isDirectory) {
        const reader = en.createReader()
        let batch: any[] = []
        do { batch = await new Promise((r) => reader.readEntries(r, () => r([]))); for (const c of batch) await walk(c, prefix + en.name + '/') } while (batch.length)
      }
    }
    if (items.length) { for (const it of items) await walk(it, '') } else out.push(...e.dataTransfer.files)
    doUpload(out)
  }

  const menuFor = (e: DirEntry) => [
    { label: e.is_dir ? '打开' : '预览', icon: e.is_dir ? <FolderOpen /> : <Eye />, onClick: () => { setSelected([]); e.is_dir ? go('files', e.path) : e.id && setPreview({ id: e.id, name: e.name, kind: e.kind }) } },
    { label: '下载', icon: <Download />, onClick: () => { location.href = withToken(`/files/${encodePath(e.path)}`) + '&download=1' }, hidden: e.is_dir },
    { label: '复制直链', icon: <Copy />, onClick: () => copyLink(e) },
    { label: '重命名', icon: <Pencil />, onClick: () => rename(e), hidden: !isAdmin },
    { label: '移动到…', icon: <FolderInput />, onClick: () => move([e.path]), hidden: !isAdmin },
    { label: '修改分类', icon: <Tags />, onClick: () => setReclass(e), hidden: !isAdmin },
    { label: '选择', icon: <Check />, onClick: () => toggle(e.path), hidden: !isAdmin },
    { label: '删除', icon: <Trash2 />, onClick: () => del([e.path]), danger: true, hidden: !isAdmin, divider: true },
  ]

  const crumbs = path ? path.split('/') : []
  const sortLabel = { name: '名称', size: '大小', mtime: '修改时间' }[sort]
  return (
    <div onDragOver={(e) => { if (isAdmin && e.dataTransfer.types.includes('Files')) { e.preventDefault(); setDragging(true) } }}
      onDragLeave={(e) => { if (e.currentTarget === e.target) setDragging(false) }} onDrop={onDrop} className="relative min-h-[60vh]">
      {dragging && (
        <div className="pointer-events-none absolute inset-0 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-primary bg-primary-soft/80 backdrop-blur-sm">
          <div className="text-center text-primary"><Upload className="mx-auto mb-2 size-8" /><div className="font-medium">松开上传到 {crumbs.at(-1) || '媒体库根目录'}</div></div>
        </div>
      )}
      <LibraryTabs value="files" go={go} />
      {/* header: breadcrumbs + actions */}
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <nav className="no-scrollbar flex min-w-0 items-center gap-0.5 overflow-x-auto text-sm">
          <button onClick={() => go('files', '')} className={cn('flex h-8 shrink-0 items-center gap-1.5 rounded-md px-2 hover:bg-surface-2', !crumbs.length ? 'text-lg font-semibold sm:text-xl' : 'text-muted')}><House className="size-4" />{!crumbs.length && '根目录'}</button>
          {crumbs.map((c, i) => (
            <span key={i} className="flex shrink-0 items-center">
              <ChevronRight className="size-4 text-muted/60" />
              <button onClick={() => go('files', crumbs.slice(0, i + 1).join('/'))} className={cn('h-8 max-w-56 truncate rounded-md px-2 hover:bg-surface-2', i === crumbs.length - 1 ? 'text-lg font-semibold sm:text-xl' : 'text-muted')}>{c}</button>
            </span>
          ))}
        </nav>
        <div className="flex items-center gap-1.5">
          <Menu items={(['name', 'size', 'mtime'] as SortKey[]).map((s) => ({ label: { name: '名称', size: '大小', mtime: '修改时间' }[s], icon: sort === s ? <Check /> : <span className="inline-block size-4" />, onClick: () => setSort(s) }))}
            trigger={(o) => <IconButton label={'排序：' + sortLabel} variant="secondary" icon={<ArrowDownUp className="size-4" />} onClick={o} />} />
          <IconButton label={view === 'list' ? '网格视图' : '列表视图'} variant="secondary" icon={view === 'list' ? <LayoutGrid className="size-4" /> : <List className="size-4" />} onClick={() => setView(view === 'list' ? 'grid' : 'list')} />
          {isAdmin && <>
            <Menu items={[
              { label: '新建文件夹', icon: <FolderPlus />, onClick: mkdir },
              { label: '上传文件夹', icon: <FolderInput />, onClick: () => dirRef.current?.click() },
              { label: '整理下载目录', icon: <Wand2 />, onClick: organizeIncoming },
              { label: '刷新', icon: <RefreshCw />, onClick: load },
            ]} trigger={(o) => <IconButton label="更多" variant="secondary" icon={<Ellipsis className="size-4" />} onClick={o} />} />
            <Button variant="primary" icon={<Upload className="size-4" />} onClick={() => fileRef.current?.click()} loading={!!upload}>{upload ? `${upload.done}/${upload.total}` : '上传'}</Button>
          </>}
          <input ref={fileRef} type="file" multiple hidden onChange={(e) => { doUpload(Array.from(e.target.files || [])); e.target.value = '' }} />
          <input ref={dirRef} type="file" multiple hidden {...({ webkitdirectory: '' } as any)} onChange={(e) => { doUpload(Array.from(e.target.files || [])); e.target.value = '' }} />
        </div>
      </div>

      {loading && entries.length === 0 ? <div className="flex justify-center py-20"><Spinner className="size-7" /></div> : sorted.length === 0 ? (
        <Empty icon={<FolderOpen />} title="空文件夹">{isAdmin && '拖拽文件或文件夹到这里上传'}</Empty>
      ) : view === 'list' ? (
        <ul className="divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface">
          {sorted.map((e) => <ListRow key={e.path} e={e} selected={selected.includes(e.path)} selecting={selected.length > 0} isAdmin={isAdmin} onOpen={() => open(e)} onToggle={() => toggle(e.path)} menu={menuFor(e)} />)}
        </ul>
      ) : (
        <div className="grid grid-cols-3 gap-x-3 gap-y-4 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 xl:grid-cols-8">
          {sorted.map((e) => <GridTile key={e.path} e={e} selected={selected.includes(e.path)} isAdmin={isAdmin} onOpen={() => open(e)} onToggle={() => toggle(e.path)} menu={menuFor(e)} />)}
        </div>
      )}

      {selected.length > 0 && (
        <div className="fixed inset-x-3 bottom-[calc(1rem+env(safe-area-inset-bottom))] z-40 mx-auto flex max-w-md items-center gap-1 rounded-2xl border border-line bg-surface p-1.5 shadow-2xl md:bottom-6">
          <IconButton label="取消选择" icon={<X className="size-5" />} onClick={() => setSelected([])} />
          <span className="flex-1 text-sm font-medium">已选 {selected.length} 项</span>
          <Button size="sm" variant="ghost" onClick={() => setSelected(selected.length === sorted.length ? [] : sorted.map((e) => e.path))}>{selected.length === sorted.length ? '取消全选' : '全选'}</Button>
          <Button size="sm" variant="ghost" icon={<FolderInput className="size-4" />} onClick={() => move(selected)}>移动</Button>
          <Button size="sm" variant="ghost" className="text-danger" icon={<Trash2 className="size-4" />} onClick={() => del(selected)}>删除</Button>
        </div>
      )}

      <Preview target={preview} list={navList} onClose={() => setPreview(null)} onNavigate={setPreview} />
      <Reclassify entry={reclass} onClose={() => { setReclass(null); load() }} />
    </div>
  )
}

type RowProps = { e: DirEntry; selected: boolean; selecting?: boolean; isAdmin: boolean; onOpen: () => void; onToggle: () => void; menu: any[] }

function ListRow({ e, selected, selecting, isAdmin, onOpen, onToggle, menu }: RowProps) {
  const lp = useLongPress(() => isAdmin && onToggle())
  return (
    <Menu items={menu} trigger={(openMenu) => (
      <li {...lp} onClick={onOpen} onContextMenu={(ev) => { ev.preventDefault(); openMenu(ev) }}
        className={cn('group flex cursor-pointer items-center gap-3 px-3 py-2.5 transition-colors sm:px-4', selected ? 'bg-primary-soft' : 'hover:bg-surface-2/60 active:bg-surface-2')}>
        {isAdmin && <div className={cn('hidden sm:block', !selecting && !selected && 'opacity-0 group-hover:opacity-100')}><Checkbox checked={selected} onChange={onToggle} /></div>}
        {['image', 'video'].includes(e.kind) && e.id ? <Thumb id={e.id} kind={e.kind} className="size-10 shrink-0 rounded-lg" /> : <FileIcon kind={e.kind} className="size-10" />}
        <div className="min-w-0 flex-1">
          <div className="truncate text-[14px]" title={e.name}>{e.name}</div>
          <div className="mt-0.5 text-xs text-muted">{e.is_dir ? `${e.children ?? 0} 项` : fmtBytes(e.size)}<span className="mx-1.5">·</span>{timeAgo(e.mtime)}</div>
        </div>
        <div onClick={(ev) => ev.stopPropagation()}>
          <IconButton size="icon-sm" label="操作" icon={<Ellipsis className="size-4" />} onClick={openMenu} className={cn(!selecting && 'sm:opacity-0 sm:group-hover:opacity-100')} />
        </div>
      </li>
    )} />
  )
}

function GridTile({ e, selected, isAdmin, onOpen, onToggle, menu }: RowProps) {
  const lp = useLongPress(() => isAdmin && onToggle())
  return (
    <Menu items={menu} trigger={(openMenu) => (
      <button {...lp} onClick={onOpen} onContextMenu={(ev) => { ev.preventDefault(); openMenu(ev) }} title={e.name} className="group relative text-left">
        <div className={cn('overflow-hidden rounded-xl ring-1 transition', selected ? 'ring-2 ring-primary' : 'ring-line group-hover:ring-primary/50')}>
          <Thumb id={e.id} kind={e.is_dir ? 'dir' : e.kind} className="aspect-square w-full" />
        </div>
        {selected && <span className="absolute right-1.5 top-1.5 flex size-5 items-center justify-center rounded-full bg-primary text-white"><Check className="size-3.5" strokeWidth={3} /></span>}
        <div className="mt-1.5 line-clamp-2 text-xs leading-snug break-all">{e.name}</div>
      </button>
    )} />
  )
}

function Reclassify({ entry, onClose }: { entry: DirEntry | null; onClose: () => void }) {
  const [f, setF] = useState({ category: 'other', title: '', year: '', season: '' })
  const [target, setTarget] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    if (!entry) return
    api('/organize/preview', { body: { name: entry.name } }).then((r) => {
      const c = r.classification
      setF({ category: c.category, title: c.title, year: c.year ? String(c.year) : '', season: c.season ? String(c.season) : '' })
      setTarget(r.target)
    })
  }, [entry])
  const save = async () => {
    setBusy(true)
    try {
      const r = await api('/fs/reclassify', { body: { path: entry!.path, category: f.category, title: f.title, year: f.year ? +f.year : null, season: f.season ? +f.season : null } })
      toast.success('已移动到 ' + r.path); onClose()
    } catch (e: any) { toast.error(e.message) } finally { setBusy(false) }
  }
  const series = ['tv', 'anime'].includes(f.category)
  return (
    <Modal open={!!entry} onClose={onClose} title="修改分类" footer={<><Button onClick={onClose}>取消</Button><Button variant="primary" loading={busy} disabled={!f.title} onClick={save}>移动并归档</Button></>}>
      <p className="mb-4 truncate text-sm text-muted">{entry?.name}</p>
      <div className="grid grid-cols-2 gap-3">
        <Field label="分类" className="col-span-2 sm:col-span-1"><Select value={f.category} onChange={(e) => setF({ ...f, category: e.target.value })} options={CATEGORIES.map((c) => ({ value: c.key, label: c.label }))} /></Field>
        <Field label="标题" className="col-span-2 sm:col-span-1"><Input value={f.title} onChange={(e) => setF({ ...f, title: e.target.value })} /></Field>
        <Field label="年份"><Input inputMode="numeric" value={f.year} onChange={(e) => setF({ ...f, year: e.target.value.replace(/\D/g, '').slice(0, 4) })} /></Field>
        {series && <Field label="季"><Input inputMode="numeric" value={f.season} onChange={(e) => setF({ ...f, season: e.target.value.replace(/\D/g, '') })} /></Field>}
      </div>
      {target && <p className="mt-4 text-xs text-muted">自动识别建议目录：<span className="font-mono">{target}</span></p>}
    </Modal>
  )
}
