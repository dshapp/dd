import { useCallback, useEffect, useMemo, useState } from 'react'
import { Breadcrumb, Button, Space, Table, App, Modal, Input, Upload, Dropdown, Segmented, Select, Form, InputNumber, Typography, Empty } from 'antd'
import { FolderFilled, FileOutlined, VideoCameraOutlined, CustomerServiceOutlined, PictureOutlined, FileTextOutlined, BookOutlined, UploadOutlined, FolderAddOutlined, ReloadOutlined, MoreOutlined, AppstoreOutlined, BarsOutlined, HomeOutlined, ThunderboltOutlined } from '@ant-design/icons'
import { api, fmtBytes, DirEntry, withToken, encodePath, CATEGORIES, auth } from '../api'
import Preview, { PreviewTarget, thumbUrl } from '../components/Preview'
import { useEvents } from '../ws'
import type { PageProps } from '../App'

const ICONS: Record<string, React.ReactNode> = {
  dir: <FolderFilled style={{ color: '#f7c948' }} />, video: <VideoCameraOutlined style={{ color: '#3b6cf6' }} />, audio: <CustomerServiceOutlined style={{ color: '#9254de' }} />,
  image: <PictureOutlined style={{ color: '#52c41a' }} />, document: <FileTextOutlined />, book: <BookOutlined style={{ color: '#fa8c16' }} />,
}
export const iconOf = (k: string) => ICONS[k] || <FileOutlined />

export default function Files({ isAdmin, go, arg }: PageProps) {
  const path = arg || ''
  const [entries, setEntries] = useState<DirEntry[]>([])
  const [loading, setLoading] = useState(false)
  const [view, setView] = useState<'list' | 'grid'>((localStorage.getItem('reshub_view') as any) || 'list')
  const [preview, setPreview] = useState<PreviewTarget | null>(null)
  const [selected, setSelected] = useState<string[]>([])
  const [reclass, setReclass] = useState<DirEntry | null>(null)
  const { message, modal } = App.useApp()

  const load = useCallback(async () => {
    setLoading(true)
    try { setEntries((await api(`/fs/list?path=${encodeURIComponent(path)}`)).entries) } catch (e: any) { message.error(e.message); setEntries([]) } finally { setLoading(false) }
  }, [path])
  useEffect(() => { load(); setSelected([]) }, [load])
  useEvents((ev) => { if (ev.type === 'library_changed') load() })

  const open = (e: DirEntry) => {
    if (e.is_dir) go('files', e.path)
    else if (e.id) setPreview({ id: e.id, name: e.name, kind: e.kind })
  }
  const previewable = useMemo(() => entries.filter(e => !e.is_dir && e.id && ['image', 'video', 'audio'].includes(e.kind)).map(e => ({ id: e.id!, name: e.name, kind: e.kind })), [entries])
  const navList = preview ? previewable.filter(p => p.kind === preview.kind || (preview.kind !== 'video' && p.kind !== 'video')) : []

  const prompt = (title: string, initial: string, cb: (v: string) => Promise<void>) => {
    let v = initial
    modal.confirm({ title, icon: null, content: <Input defaultValue={initial} autoFocus onChange={(e) => (v = e.target.value)} />, onOk: async () => { try { await cb(v.trim()); load() } catch (e: any) { message.error(e.message); throw e } } })
  }
  const join = (n: string) => (path ? path + '/' : '') + n
  const del = (paths: string[]) => modal.confirm({ title: `删除 ${paths.length} 项？`, content: '此操作不可恢复', okType: 'danger', onOk: async () => { await api('/fs/delete', { body: { paths } }); setSelected([]); load() } })

  const menuFor = (e: DirEntry) => ({
    items: [
      { key: 'open', label: e.is_dir ? '打开' : '预览' },
      !e.is_dir && { key: 'download', label: '下载' },
      { key: 'link', label: '复制直链' },
      isAdmin && { key: 'rename', label: '重命名' },
      isAdmin && { key: 'move', label: '移动到…' },
      isAdmin && { key: 'reclass', label: '修改分类（自动归档）' },
      isAdmin && { type: 'divider' as const },
      isAdmin && { key: 'delete', label: '删除', danger: true },
    ].filter(Boolean) as any,
    onClick: async ({ key, domEvent }: any) => {
      domEvent.stopPropagation()
      if (key === 'open') open(e)
      if (key === 'download') location.href = withToken(`/files/${encodePath(e.path)}`) + '&download=1'
      if (key === 'link') {
        const t = (await api('/auth/media-token')).token
        await navigator.clipboard.writeText(location.origin + withToken(`/files/${encodePath(e.path)}${e.is_dir ? '/' : ''}`, t)); message.success('已复制（24 小时有效）')
      }
      if (key === 'rename') prompt('重命名', e.name, async (v) => { await api('/fs/rename', { body: { from: e.path, to: join(v) } }) })
      if (key === 'move') prompt('移动到（媒体库内的相对路径）', e.path, async (v) => { await api('/fs/rename', { body: { from: e.path, to: v } }) })
      if (key === 'reclass') setReclass(e)
      if (key === 'delete') del([e.path])
    },
  })

  const upload = async (files: File[]) => {
    const fd = new FormData()
    files.forEach(f => fd.append('file', f, (f as any).webkitRelativePath || f.name))
    const hide = message.loading(`上传 ${files.length} 个文件…`, 0)
    try {
      const r = await fetch(`/api/fs/upload?path=${encodeURIComponent(path)}`, { method: 'POST', body: fd, headers: { Authorization: 'Bearer ' + auth.token } })
      if (!r.ok) throw new Error((await r.json()).message)
      message.success('上传完成'); load()
    } catch (e: any) { message.error(e.message) } finally { hide() }
  }

  const crumbs = path ? path.split('/') : []
  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      <Breadcrumb items={[{ title: <a onClick={() => go('files', '')}><HomeOutlined /> 媒体库</a> }, ...crumbs.map((c, i) => ({ title: <a onClick={() => go('files', crumbs.slice(0, i + 1).join('/'))}>{c}</a> }))]} />
      <Space wrap>
        {isAdmin && <>
          <Upload multiple showUploadList={false} beforeUpload={(f, list) => { if (f === list[list.length - 1]) upload(list as any); return false }}><Button icon={<UploadOutlined />}>上传文件</Button></Upload>
          <Upload directory showUploadList={false} beforeUpload={(f, list) => { if (f === list[list.length - 1]) upload(list as any); return false }}><Button icon={<UploadOutlined />}>上传文件夹</Button></Upload>
          <Button icon={<FolderAddOutlined />} onClick={() => prompt('新建文件夹', '', async (v) => { await api('/fs/mkdir', { body: { path: join(v) } }) })}>新建文件夹</Button>
          <Button icon={<ThunderboltOutlined />} onClick={async () => { try { const r = await api('/organize/run', { method: 'POST' }); message.success(`整理了 ${r.organized.length} 项下载目录中的内容`) } catch (e: any) { message.error(e.message) } }}>整理下载目录</Button>
          {selected.length > 0 && <Button danger onClick={() => del(selected)}>删除所选（{selected.length}）</Button>}
        </>}
        <Button icon={<ReloadOutlined />} onClick={load} />
        <Segmented value={view} onChange={(v) => { setView(v as any); localStorage.setItem('reshub_view', v as string) }} options={[{ value: 'list', icon: <BarsOutlined /> }, { value: 'grid', icon: <AppstoreOutlined /> }]} />
      </Space>
      {view === 'list' ? (
        <Table<DirEntry> rowKey="path" size="small" loading={loading} dataSource={entries} pagination={false}
          rowSelection={isAdmin ? { selectedRowKeys: selected, onChange: (k) => setSelected(k as string[]) } : undefined}
          onRow={(e) => ({ onDoubleClick: () => open(e) })}
          columns={[
            { title: '名称', dataIndex: 'name', sorter: (a, b) => a.name.localeCompare(b.name), render: (n, e) => <Space><span style={{ fontSize: 18 }}>{iconOf(e.kind)}</span><a onClick={() => open(e)} style={{ wordBreak: 'break-all' }}>{n}</a></Space> },
            { title: '大小', dataIndex: 'size', width: 110, sorter: (a, b) => a.size - b.size, render: (s, e) => e.is_dir ? <Typography.Text type="secondary">{e.children} 项</Typography.Text> : fmtBytes(s) },
            { title: '修改时间', dataIndex: 'mtime', width: 170, className: 'hide-mobile', sorter: (a, b) => a.mtime - b.mtime, render: (t) => new Date(t * 1000).toLocaleString() },
            { title: '', width: 50, render: (_, e) => <Dropdown menu={menuFor(e)} trigger={['click']}><Button size="small" type="text" icon={<MoreOutlined />} /></Dropdown> },
          ]} />
      ) : entries.length === 0 ? <Empty /> : (
        <div className="grid">
          {entries.map((e) => (
            <Dropdown key={e.path} menu={menuFor(e)} trigger={['contextMenu']}>
              <div className="tile" onClick={() => open(e)} title={e.name}>
                <div className="thumb">{!e.is_dir && e.id && ['image', 'video', 'audio'].includes(e.kind) ? <Thumb id={e.id} fallback={iconOf(e.kind)} /> : iconOf(e.kind)}</div>
                <div className="name">{e.name}</div>
              </div>
            </Dropdown>
          ))}
        </div>
      )}
      <Preview target={preview} list={navList} onClose={() => setPreview(null)} onNavigate={setPreview} />
      <Reclassify entry={reclass} onClose={() => { setReclass(null); load() }} />
    </Space>
  )
}

export function Thumb({ id, fallback }: { id: number; fallback: React.ReactNode }) {
  const [failed, setFailed] = useState(false)
  if (failed) return <>{fallback}</>
  return <img loading="lazy" src={thumbUrl(id)} onError={() => setFailed(true)} />
}

function Reclassify({ entry, onClose }: { entry: DirEntry | null; onClose: () => void }) {
  const [form] = Form.useForm()
  const [target, setTarget] = useState('')
  const { message } = App.useApp()
  useEffect(() => {
    if (!entry) return
    api('/organize/preview', { body: { name: entry.name } }).then((r) => {
      form.setFieldsValue({ category: r.classification.category, title: r.classification.title, year: r.classification.year, season: r.classification.season })
      setTarget(r.target)
    })
  }, [entry])
  return (
    <Modal open={!!entry} title={`修改分类：${entry?.name}`} onCancel={onClose} destroyOnHidden
      onOk={async () => { try { const r = await api('/fs/reclassify', { body: { path: entry!.path, ...form.getFieldsValue() } }); message.success('已移动到 ' + r.path); onClose() } catch (e: any) { message.error(e.message) } }}>
      <Form form={form} layout="vertical">
        <Form.Item name="category" label="分类"><Select options={CATEGORIES.map(c => ({ value: c.key, label: c.label }))} /></Form.Item>
        <Form.Item name="title" label="标题" rules={[{ required: true }]}><Input /></Form.Item>
        <Space><Form.Item name="year" label="年份"><InputNumber min={1870} max={2100} /></Form.Item><Form.Item name="season" label="季"><InputNumber min={0} max={199} /></Form.Item></Space>
      </Form>
      <Typography.Text type="secondary">AI/规则建议目录：{target}</Typography.Text>
    </Modal>
  )
}
