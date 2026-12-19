import { useEffect, useMemo, useState } from 'react'
import { Table, Tag, Button, Space, App, Input, Card, Typography, Descriptions } from 'antd'
import { api, catLabel } from '../api'
import type { PageProps } from '../App'

export default function OrganizeLog({ isAdmin, go }: PageProps) {
  const [rows, setRows] = useState<any[]>([])
  const [loading, setLoading] = useState(false)
  const [name, setName] = useState('')
  const [preview, setPreview] = useState<any>(null)
  const { message, modal } = App.useApp()
  const load = async () => { setLoading(true); try { setRows(await api('/organize/log')) } finally { setLoading(false) } }
  useEffect(() => { load() }, [])

  // group rows by batch
  const batches = useMemo(() => {
    const m = new Map<string, any>()
    for (const r of rows) {
      const b = m.get(r.batch) || { ...r, files: 0, states: new Set<string>() }
      b.files++; b.states.add(r.state); m.set(r.batch, b)
    }
    return [...m.values()]
  }, [rows])

  const undo = (b: any) => modal.confirm({
    title: '撤销整理？', content: `将把 ${b.files} 个文件移回原位置`,
    onOk: async () => { try { const r = await api(`/organize/undo/${b.batch}`, { method: 'POST' }); message.success(`已还原 ${r.undone} 个文件`); load() } catch (e: any) { message.error(e.message) } },
  })

  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      <Card size="small" title="分类测试（不移动文件）">
        <Input.Search placeholder="输入一个资源名，如 The.Last.of.Us.S01E03.1080p.WEB-DL 或 [喵萌奶茶屋] 葬送的芙莉莲 [05][1080p]" enterButton="分析" value={name} onChange={(e) => setName(e.target.value)}
          onSearch={async (v) => { if (!v.trim()) return; try { setPreview(await api('/organize/preview', { body: { name: v } })) } catch (e: any) { message.error(e.message) } }} />
        {preview && <Descriptions size="small" column={{ xs: 1, md: 3 }} style={{ marginTop: 12 }} items={[
          { key: 'c', label: '分类', children: <Tag color="blue">{catLabel(preview.classification.category)}</Tag> },
          { key: 't', label: '标题', children: preview.classification.title },
          { key: 'y', label: '年份/季', children: `${preview.classification.year ?? '-'} / ${preview.classification.season ?? '-'}` },
          { key: 'm', label: '方式', children: preview.classification.method === 'ai' ? 'AI' : `规则（置信度 ${preview.classification.confidence.toFixed(2)}）` },
          { key: 'd', label: '目标目录', children: <span className="mono">{preview.target}</span> },
        ]} />}
      </Card>
      <Table rowKey="batch" size="small" loading={loading} dataSource={batches} pagination={{ pageSize: 50 }} scroll={{ x: 800 }}
        columns={[
          { title: '时间', dataIndex: 'created_at', width: 170, render: (t) => new Date(t).toLocaleString() },
          { title: '标题', dataIndex: 'title', render: (t, b) => <div><div>{t}</div><Typography.Text type="secondary" className="mono">{b.to_rel}</Typography.Text></div> },
          { title: '分类', dataIndex: 'category', width: 80, render: (c) => <Tag color="blue">{catLabel(c)}</Tag> },
          { title: '方式', dataIndex: 'method', width: 70, render: (m) => <Tag color={m === 'ai' ? 'purple' : m === 'manual' ? 'gold' : 'default'}>{m === 'ai' ? 'AI' : m === 'manual' ? '手动' : '规则'}</Tag> },
          { title: '文件', dataIndex: 'files', width: 60 },
          { title: '状态', width: 80, render: (_, b) => [...b.states].map((s: string) => <Tag key={s} color={s === 'done' ? 'green' : s === 'undone' ? 'default' : 'red'}>{({ done: '完成', undone: '已撤销', failed: '失败', pending: '进行中' } as any)[s] || s}</Tag>) },
          {
            title: '操作', width: 150, render: (_, b) => <Space>
              {b.states.has('done') && <Button size="small" onClick={() => go('files', b.to_rel.split('/').slice(0, -1).join('/'))}>打开</Button>}
              {isAdmin && b.states.has('done') && b.mode !== undefined && <Button size="small" danger onClick={() => undo(b)}>撤销</Button>}
            </Space>,
          },
        ]} />
    </Space>
  )
}
