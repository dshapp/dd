import { useEffect, useState } from 'react'
import { ChevronLeft, Copy, Pencil, Plus, RefreshCw, Rss as RssIcon, Trash2 } from 'lucide-react'
import { api, CATEGORIES, copyText, timeAgo } from '../api'
import { Badge, Button, Card, Chip, Empty, Field, IconButton, Input, Modal, PageHeader, Switch, toast, useDialogs } from '../ui'
import type { PageProps } from '../App'

export default function Rss({ isAdmin, go }: PageProps) {
  const [rows, setRows] = useState<any[]>([])
  const [edit, setEdit] = useState<any>(null)
  const [feedCat, setFeedCat] = useState('')
  const [feedToken, setFeedToken] = useState('')
  const [checking, setChecking] = useState<number | null>(null)
  const dialogs = useDialogs()
  const load = () => api('/rss').then(setRows).catch((e) => toast.error(e.message))
  useEffect(() => { load(); api('/auth/feed-token').then((r) => setFeedToken(r.token)) }, [])

  const save = async () => {
    try {
      if (edit.id) await api(`/rss/${edit.id}`, { method: 'PUT', body: edit })
      else await api('/rss', { body: edit })
      setEdit(null); load(); toast.success('已保存')
    } catch (e: any) { toast.error(e.message) }
  }
  const check = async (r: any) => {
    setChecking(r.id)
    try { const x = await api(`/rss/${r.id}/check`, { method: 'POST' }); toast.success(x.added ? `新增 ${x.added} 个下载` : '没有新的匹配条目'); load() } catch (e: any) { toast.error(e.message); load() } finally { setChecking(null) }
  }
  const remove = async (r: any) => {
    if (await dialogs.confirm({ title: `删除订阅“${r.name}”？`, okText: '删除', danger: true })) { await api(`/rss/${r.id}`, { method: 'DELETE' }); load() }
  }
  const feedUrl = `${location.origin}/rss/library.xml?token=${feedToken}${feedCat ? '&category=' + feedCat : ''}`

  return (
    <div>
      <button onClick={() => go('downloads')} className="mb-2 inline-flex items-center gap-1 text-sm text-muted hover:text-fg"><ChevronLeft className="size-4" />返回下载</button>
      <PageHeader title="RSS 订阅" sub="订阅后，有新的匹配资源发布时自动下载" actions={isAdmin && <Button variant="primary" icon={<Plus className="size-4" />} onClick={() => setEdit({ name: '', url: '', filter: '', enabled: true })}>添加订阅</Button>} />

      <h2 className="mb-2 text-sm font-medium text-muted">自动下载订阅</h2>
      {rows.length === 0 ? (
        <Card className="mb-8"><Empty icon={<RssIcon />} title="还没有订阅">添加种子站或 Torznab 的 RSS 地址，新条目标题匹配过滤规则时会自动下载。首次检查只记录现有条目，不会下载历史内容。</Empty></Card>
      ) : (
        <ul className="mb-8 space-y-2">
          {rows.map((r) => (
            <li key={r.id} className="flex items-start gap-3 rounded-xl border border-line bg-surface p-3 sm:p-4">
              <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-warning/12 text-warning"><RssIcon className="size-5" /></span>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2"><span className="font-medium">{r.name}</span>{r.enabled ? <Badge tone="success">启用</Badge> : <Badge>停用</Badge>}{r.filter && <Badge className="font-mono">{r.filter}</Badge>}</div>
                <div className="mt-0.5 truncate font-mono text-xs text-muted">{r.url}</div>
                <div className="mt-1 text-xs text-muted">{r.last_checked ? '上次检查 ' + timeAgo(r.last_checked) : '尚未检查'}</div>
                {r.last_error && <div className="mt-1 text-xs text-danger break-all">{r.last_error}</div>}
              </div>
              {isAdmin && (
                <div className="flex shrink-0">
                  <IconButton label="立即检查" icon={<RefreshCw className={'size-4 ' + (checking === r.id ? 'animate-spin' : '')} />} onClick={() => check(r)} />
                  <IconButton label="编辑" icon={<Pencil className="size-4" />} onClick={() => setEdit({ ...r })} />
                  <IconButton label="删除" icon={<Trash2 className="size-4" />} onClick={() => remove(r)} className="hover:text-danger" />
                </div>
              )}
            </li>
          ))}
        </ul>
      )}

      <h2 className="mb-2 text-sm font-medium text-muted">进阶：把媒体库输出为 RSS</h2>
      <Card className="p-4">
        <p className="mb-3 text-sm text-muted">可在播客客户端、阅读器或其他下载器里订阅新入库的资源，链接自带只读令牌。</p>
        <div className="no-scrollbar -mx-4 mb-3 flex gap-2 overflow-x-auto px-4">
          <Chip active={!feedCat} onClick={() => setFeedCat('')}>全部</Chip>
          {CATEGORIES.map((c) => <Chip key={c.key} active={feedCat === c.key} onClick={() => setFeedCat(c.key)}>{c.label}</Chip>)}
        </div>
        <div className="flex gap-2">
          <Input readOnly value={feedUrl} className="font-mono text-xs" onFocus={(e) => e.target.select()} />
          <Button icon={<Copy className="size-4" />} onClick={async () => { if (await copyText(feedUrl)) toast.success('已复制') }}>复制</Button>
        </div>
      </Card>

      <Modal open={!!edit} onClose={() => setEdit(null)} title={edit?.id ? '编辑订阅' : '添加订阅'}
        footer={<><Button onClick={() => setEdit(null)}>取消</Button><Button variant="primary" disabled={!edit?.name || !edit?.url} onClick={save}>保存</Button></>}>
        {edit && (
          <div className="space-y-4">
            <Field label="名称"><Input value={edit.name} onChange={(e) => setEdit({ ...edit, name: e.target.value })} placeholder="例如：葬送的芙莉莲 简中" /></Field>
            <Field label="RSS 地址"><Input value={edit.url} onChange={(e) => setEdit({ ...edit, url: e.target.value })} placeholder="https://nyaa.si/?page=rss&q=…" inputMode="url" /></Field>
            <Field label="标题过滤（正则，不区分大小写）" hint="留空表示全部下载，例如 1080p.*(简|CHS)"><Input value={edit.filter} onChange={(e) => setEdit({ ...edit, filter: e.target.value })} className="font-mono" /></Field>
            <Switch checked={edit.enabled} onChange={(v) => setEdit({ ...edit, enabled: v })} label="启用" />
          </div>
        )}
      </Modal>
    </div>
  )
}