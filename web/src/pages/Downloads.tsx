import { useCallback, useEffect, useState } from 'react'
import { Button, Space, Table, Progress, Tag, Modal, Input, Upload, Tabs, App, Popconfirm, Checkbox, Form, InputNumber, Typography, Statistic, Card, Row, Col, Segmented, Drawer, Descriptions } from 'antd'
import { PlusOutlined, PauseOutlined, CaretRightOutlined, DeleteOutlined, InboxOutlined, FolderOutlined, ReloadOutlined, InfoCircleOutlined } from '@ant-design/icons'
import { api, fmtBytes, fmtSpeed, fmtDuration, eta, Task, Live } from '../api'
import { useEvents } from '../ws'
import type { PageProps } from '../App'

const STATUS: Record<string, [string, string]> = {
  queued: ['等待中', 'default'], active: ['下载中', 'processing'], paused: ['已暂停', 'warning'], seeding: ['做种中', 'cyan'],
  complete: ['已完成', 'success'], organized: ['已整理', 'green'], error: ['出错', 'error'],
}

export default function Downloads({ isAdmin, go }: PageProps) {
  const [tasks, setTasks] = useState<Task[]>([])
  const [live, setLive] = useState<Record<number, Live>>({})
  const [global, setGlobal] = useState<any>({})
  const [engine, setEngine] = useState(true)
  const [filter, setFilter] = useState('all')
  const [adding, setAdding] = useState(false)
  const [detail, setDetail] = useState<Task | null>(null)
  const [selected, setSelected] = useState<number[]>([])
  const { message } = App.useApp()

  const load = useCallback(async () => {
    try {
      const r = await api(`/tasks?filter=${filter === 'all' ? '' : filter}`)
      setTasks(r.tasks); setEngine(r.engine); setGlobal(r.global)
      setLive(Object.fromEntries(r.live.map((l: Live) => [l.id, l])))
    } catch (e: any) { message.error(e.message) }
  }, [filter])
  useEffect(() => { load() }, [load])
  useEffect(() => { const t = setInterval(load, 10000); return () => clearInterval(t) }, [load])

  useEvents((ev) => {
    if (ev.type === 'tasks') {
      setGlobal(ev.global)
      const m: Record<number, Live> = Object.fromEntries(ev.tasks.map((l: Live) => [l.id, l]))
      setLive(m)
      // refresh list when a task we show as active disappears from the live set (finished / errored)
      setTasks((ts) => {
        if (ts.some(t => ['queued', 'active', 'seeding'].includes(t.status) && !m[t.id] && t.gid)) setTimeout(load, 300)
        return ts
      })
    } else if (ev.type === 'task_finished' || ev.type === 'organized') {
      load()
      if (ev.type === 'task_finished') message.success('下载完成：' + ev.name)
    } else if (ev.type === 'notice') {
      message[ev.level === 'error' ? 'error' : 'info'](ev.message)
    }
  })

  const act = async (path: string, method = 'POST') => { try { await api(path, { method }); load() } catch (e: any) { message.error(e.message) } }
  const bulk = async (op: 'pause' | 'resume' | 'delete', del = false) => {
    for (const id of selected) {
      try { await api(op === 'delete' ? `/tasks/${id}?delete_files=${del}` : `/tasks/${id}/${op}`, { method: op === 'delete' ? 'DELETE' : 'POST' }) } catch (e: any) { message.error(`#${id}: ${e.message}`) }
    }
    setSelected([]); load()
  }

  const view = tasks.map((t) => {
    const l = live[t.id]
    return l ? { ...t, status: l.status, total: l.total, completed: l.completed, name: l.name || t.name, _l: l } : { ...t, _l: undefined as Live | undefined }
  })

  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      {!engine && <Card size="small" style={{ borderColor: '#ff4d4f' }}>下载引擎 aria2 未运行，请到 <a onClick={() => go('status')}>系统状态</a> 查看原因。</Card>}
      <Row gutter={12}>
        <Col xs={12} md={6}><Card size="small"><Statistic title="下载速度" value={fmtSpeed(Number(global.downloadSpeed || 0))} /></Card></Col>
        <Col xs={12} md={6}><Card size="small"><Statistic title="上传速度" value={fmtSpeed(Number(global.uploadSpeed || 0))} /></Card></Col>
        <Col xs={12} md={6}><Card size="small"><Statistic title="活动 / 等待" value={`${global.numActive || 0} / ${global.numWaiting || 0}`} /></Card></Col>
        <Col xs={12} md={6}><Card size="small"><Statistic title="任务总数" value={tasks.length} /></Card></Col>
      </Row>
      <Space wrap>
        {isAdmin && <Button type="primary" icon={<PlusOutlined />} onClick={() => setAdding(true)}>新建下载</Button>}
        <Segmented value={filter} onChange={(v) => setFilter(v as string)} options={[{ value: 'all', label: '全部' }, { value: 'active', label: '进行中' }, { value: 'finished', label: '已完成' }, { value: 'error', label: '出错' }]} />
        {isAdmin && <>
          <Button icon={<PauseOutlined />} onClick={() => selected.length ? bulk('pause') : act('/tasks/pause-all')}>{selected.length ? '暂停所选' : '全部暂停'}</Button>
          <Button icon={<CaretRightOutlined />} onClick={() => selected.length ? bulk('resume') : act('/tasks/resume-all')}>{selected.length ? '继续所选' : '全部开始'}</Button>
          {selected.length > 0 && <Popconfirm title={`删除 ${selected.length} 个任务？`} onConfirm={() => bulk('delete')} okText="删除任务"><Button danger icon={<DeleteOutlined />}>删除所选</Button></Popconfirm>}
        </>}
        <Button icon={<ReloadOutlined />} onClick={load} />
      </Space>
      <Table
        rowKey="id"
        size="small"
        dataSource={view}
        pagination={{ pageSize: 50 }}
        scroll={{ x: 900 }}
        rowSelection={isAdmin ? { selectedRowKeys: selected, onChange: (k) => setSelected(k as number[]) } : undefined}
        columns={[
          {
            title: '名称', dataIndex: 'name', render: (n, t) => (
              <div>
                <div style={{ wordBreak: 'break-all' }}>{n || t.source.slice(0, 80)}</div>
                <Space size={4}><Tag>{t.kind}</Tag>{t.error && <Typography.Text type="danger" style={{ fontSize: 12 }}>{t.error}</Typography.Text>}</Space>
              </div>
            ),
          },
          {
            title: '进度', width: 220, render: (_, t) => {
              const pct = t.total > 0 ? Math.floor((t.completed / t.total) * 1000) / 10 : 0
              const done = ['complete', 'organized'].includes(t.status)
              return <div><Progress percent={done ? 100 : pct} size="small" status={t.status === 'error' ? 'exception' : t.status === 'active' ? 'active' : undefined} /><Typography.Text type="secondary" style={{ fontSize: 12 }}>{fmtBytes(t.completed)} / {t.total ? fmtBytes(t.total) : '?'}</Typography.Text></div>
            },
          },
          { title: '速度', width: 150, render: (_, t) => t._l ? <div style={{ fontSize: 12 }}><div>↓ {fmtSpeed(t._l.speed)}</div><div>↑ {fmtSpeed(t._l.upload_speed)} · {t._l.connections} 连接</div></div> : '-' },
          { title: '剩余', width: 80, className: 'hide-mobile', render: (_, t) => t._l && t.status === 'active' ? fmtDuration(eta(t.total, t.completed, t._l.speed)) : '-' },
          { title: '状态', dataIndex: 'status', width: 90, render: (s) => <Tag color={STATUS[s]?.[1]}>{STATUS[s]?.[0] || s}</Tag> },
          {
            title: '操作', width: 170, fixed: 'right', render: (_, t) => (
              <Space size={4}>
                {isAdmin && ['active', 'queued', 'seeding'].includes(t.status) && <Button size="small" icon={<PauseOutlined />} onClick={() => act(`/tasks/${t.id}/pause`)} />}
                {isAdmin && ['paused', 'error'].includes(t.status) && <Button size="small" icon={<CaretRightOutlined />} onClick={() => act(`/tasks/${t.id}/resume`)} />}
                {isAdmin && t.status === 'complete' && <Button size="small" onClick={() => act(`/tasks/${t.id}/organize`)}>整理</Button>}
                {t.organized_path && <Button size="small" icon={<FolderOutlined />} onClick={() => go('files', parentIfFile(t.organized_path!))} />}
                <Button size="small" icon={<InfoCircleOutlined />} onClick={() => setDetail(t)} />
                {isAdmin && <DeleteTask id={t.id} done={['complete', 'organized'].includes(t.status)} onDone={load} />}
              </Space>
            ),
          },
        ]}
      />
      <AddModal open={adding} onClose={() => { setAdding(false); load() }} />
      <TaskDetail task={detail} onClose={() => setDetail(null)} isAdmin={isAdmin} />
    </Space>
  )
}

/** organized_path is a library relative file or folder; open the folder that contains it. */
function parentIfFile(p: string) {
  const last = p.split('/').pop() || ''
  return /\.[A-Za-z0-9]{2,5}$/.test(last) ? p.split('/').slice(0, -1).join('/') : p
}

function DeleteTask({ id, done, onDone }: { id: number; done: boolean; onDone: () => void }) {
  const [del, setDel] = useState(false)
  const { message } = App.useApp()
  return (
    <Popconfirm
      title="删除任务"
      description={<Checkbox checked={del} onChange={(e) => setDel(e.target.checked)}>{done ? '同时删除未整理的已下载文件' : '同时删除已下载的文件'}</Checkbox>}
      onConfirm={async () => { try { await api(`/tasks/${id}?delete_files=${del}`, { method: 'DELETE' }); onDone() } catch (e: any) { message.error(e.message) } }}
    >
      <Button size="small" danger icon={<DeleteOutlined />} />
    </Popconfirm>
  )
}

function AddModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [text, setText] = useState('')
  const [files, setFiles] = useState<File[]>([])
  const [tab, setTab] = useState('links')
  const [busy, setBusy] = useState(false)
  const [form] = Form.useForm()
  const { message } = App.useApp()

  const submit = async () => {
    const o = form.getFieldsValue()
    const options: any = { headers: (o.headers || '').split('\n').map((s: string) => s.trim()).filter(Boolean), paused: !!o.paused }
    if (o.split) options.split = o.split
    if (o.out) options.out = o.out
    if (o.limit) options.max_download_limit = o.limit
    setBusy(true)
    try {
      if (tab === 'links') {
        if (!text.trim()) return
        const r = await api('/tasks', { body: { uris: [text], options, auto_organize: o.auto !== false } })
        message.success(`已添加 ${r.added.length} 个任务`)
        r.errors.forEach((e: any) => message.error(e.uri.slice(0, 60) + ': ' + e.message))
      } else {
        if (!files.length) return
        const fd = new FormData()
        files.forEach(f => fd.append('file', f, f.name))
        fd.append('options', JSON.stringify(options))
        fd.append('auto_organize', String(o.auto !== false))
        await api('/tasks/torrent', { form: fd })
        message.success(`已添加 ${files.length} 个种子`)
      }
      setText(''); setFiles([]); onClose()
    } catch (e: any) { message.error(e.message) } finally { setBusy(false) }
  }

  return (
    <Modal open={open} title="新建下载" onCancel={onClose} onOk={submit} confirmLoading={busy} okText="开始下载" width={640} destroyOnHidden>
      <Tabs activeKey={tab} onChange={setTab} items={[
        { key: 'links', label: '链接', children: <Input.TextArea rows={6} value={text} onChange={(e) => setText(e.target.value)} placeholder={'每行一个链接，支持 HTTP / HTTPS / FTP / SFTP / 磁力链接 / 种子 URL / Metalink / 迅雷 thunder://'} /> },
        {
          key: 'torrent', label: '种子 / Metalink 文件', children: (
            <Upload.Dragger multiple accept=".torrent,.metalink,.meta4" beforeUpload={(f) => { setFiles((x) => [...x, f]); return false }} onRemove={(f) => setFiles((x) => x.filter(y => y.name !== f.name))} fileList={files.map((f, i) => ({ uid: String(i), name: f.name, status: 'done' as const }))}>
              <p className="ant-upload-drag-icon"><InboxOutlined /></p>
              <p>点击或拖拽 .torrent / .metalink 文件到此处</p>
            </Upload.Dragger>
          ),
        },
      ]} />
      <Form form={form} layout="vertical" initialValues={{ auto: true }} style={{ marginTop: 12 }}>
        <Row gutter={12}>
          <Col span={8}><Form.Item name="split" label="分片连接数"><InputNumber min={1} max={64} placeholder="默认 16" style={{ width: '100%' }} /></Form.Item></Col>
          <Col span={8}><Form.Item name="limit" label="限速"><Input placeholder="如 2M，空为不限" /></Form.Item></Col>
          <Col span={8}><Form.Item name="out" label="保存文件名"><Input placeholder="自动" /></Form.Item></Col>
        </Row>
        <Form.Item name="headers" label="请求头（每行一个，如 Cookie: a=b / Referer: https://…）"><Input.TextArea rows={2} /></Form.Item>
        <Space>
          <Form.Item name="auto" valuePropName="checked" noStyle><Checkbox>完成后自动 AI 整理</Checkbox></Form.Item>
          <Form.Item name="paused" valuePropName="checked" noStyle><Checkbox>添加后暂停（可先选择 BT 文件）</Checkbox></Form.Item>
        </Space>
      </Form>
    </Modal>
  )
}

function TaskDetail({ task, onClose, isAdmin }: { task: Task | null; onClose: () => void; isAdmin: boolean }) {
  const [files, setFiles] = useState<any[]>([])
  const [peers, setPeers] = useState<any>(null)
  const [sel, setSel] = useState<string[]>([])
  const { message } = App.useApp()
  useEffect(() => {
    if (!task) return
    setFiles([]); setPeers(null)
    if (task.gid && !['complete', 'organized'].includes(task.status)) {
      api(`/tasks/${task.id}/files`).then((f) => { setFiles(f); setSel(f.filter((x: any) => x.selected === 'true').map((x: any) => x.index)) }).catch(() => {})
      api(`/tasks/${task.id}/peers`).then(setPeers).catch(() => {})
    }
  }, [task])
  const save = async () => {
    try { await api(`/tasks/${task!.id}/files`, { method: 'PUT', body: { select: sel.join(',') } }); message.success('已更新文件选择') } catch (e: any) { message.error(e.message) }
  }
  return (
    <Drawer open={!!task} onClose={onClose} width={Math.min(720, window.innerWidth)} title={task?.name || '任务详情'}>
      {task && <Descriptions column={1} size="small" bordered items={[
        { key: 'src', label: '来源', children: <span className="mono">{task.source}</span> },
        { key: 'kind', label: '类型', children: task.kind },
        { key: 'created', label: '创建时间', children: task.created_at },
        { key: 'fin', label: '完成时间', children: task.finished_at || '-' },
        { key: 'org', label: '整理位置', children: task.organized_path || '-' },
        { key: 'conn', label: '连接 / 做种', children: peers ? `${peers.status.connections ?? '-'} / ${peers.status.numSeeders ?? '-'}` : '-' },
      ]} />}
      {files.length > 0 && <>
        <Typography.Title level={5} style={{ marginTop: 16 }}>文件（{files.length}）</Typography.Title>
        <Table size="small" rowKey="index" dataSource={files} pagination={false}
          rowSelection={isAdmin && files.length > 1 ? { selectedRowKeys: sel, onChange: (k) => setSel(k as string[]) } : undefined}
          columns={[
            { title: '路径', dataIndex: 'path', render: (p: string) => <span className="mono">{p.split('/').slice(-2).join('/')}</span> },
            { title: '大小', dataIndex: 'length', width: 90, render: (l: string) => fmtBytes(Number(l)) },
            { title: '进度', width: 90, render: (_, f: any) => Number(f.length) ? Math.floor(Number(f.completedLength) * 100 / Number(f.length)) + '%' : '-' },
          ]} />
        {isAdmin && files.length > 1 && <Button style={{ marginTop: 8 }} type="primary" onClick={save} disabled={!sel.length}>仅下载所选文件</Button>}
      </>}
    </Drawer>
  )
}
