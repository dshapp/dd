import { useEffect, useState } from 'react'
import { Input, Select, Table, Button, Space, Tag, Alert, App, Tooltip, Typography, Modal } from 'antd'
import { DownloadOutlined, CopyOutlined, LinkOutlined } from '@ant-design/icons'
import { api, fmtBytes, SearchResult, CATEGORIES, catLabel } from '../api'
import type { PageProps } from '../App'

export default function SearchPage({ isAdmin, go }: PageProps) {
  const [q, setQ] = useState('')
  const [cat, setCat] = useState('')
  const [providers, setProviders] = useState<string[]>([])
  const [selected, setSelected] = useState<string[]>([])
  const [loading, setLoading] = useState(false)
  const [res, setRes] = useState<{ results: SearchResult[]; errors: { provider: string; message: string }[]; took_ms: number } | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const { message } = App.useApp()

  useEffect(() => { api<string[]>('/search/providers').then(setProviders).catch(() => {}) }, [])
  useEffect(() => {
    if (!localStorage.getItem('reshub_disclaimer')) {
      Modal.info({ title: '使用声明', content: '搜索结果来自第三方公开索引。请仅下载你有权获取的内容，并遵守当地法律法规。', onOk: () => localStorage.setItem('reshub_disclaimer', '1') })
    }
  }, [])

  const run = async () => {
    if (!q.trim()) return
    setLoading(true)
    try {
      setRes(await api(`/search?q=${encodeURIComponent(q)}&cat=${cat}&providers=${selected.join(',')}`))
    } catch (e: any) { message.error(e.message) } finally { setLoading(false) }
  }

  const linkOf = async (r: SearchResult): Promise<string> => {
    if (r.magnet) return r.magnet
    if (r.torrent_url) return r.torrent_url
    if (r.details) { const x = await api('/search/resolve', { body: { details: r.details } }); r.magnet = x.magnet; return x.magnet }
    throw new Error('无可用链接')
  }

  const download = async (r: SearchResult) => {
    setBusy(r.title)
    try {
      const link = await linkOf(r)
      await api('/tasks', { body: { uris: [link] } })
      message.success({ content: <span>已添加：{r.title} <a onClick={() => go('downloads')}>查看</a></span> })
    } catch (e: any) { message.error(e.message) } finally { setBusy(null) }
  }

  const copy = async (r: SearchResult) => {
    try { await navigator.clipboard.writeText(await linkOf(r)); message.success('已复制链接') } catch (e: any) { message.error(e.message) }
  }

  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      <Space.Compact style={{ width: '100%' }}>
        <Select value={cat} onChange={setCat} style={{ width: 110 }} options={[{ value: '', label: '全部' }, ...CATEGORIES.slice(0, 7).map(c => ({ value: c.key, label: c.label }))]} />
        <Input.Search value={q} onChange={(e) => setQ(e.target.value)} onSearch={run} enterButton="搜索" loading={loading} placeholder="输入影片、剧集、软件、音乐名称…" allowClear size="middle" />
      </Space.Compact>
      <Select mode="multiple" allowClear placeholder="全部来源" value={selected} onChange={setSelected} style={{ minWidth: 260 }} options={providers.map(p => ({ value: p, label: p }))} />
      {res?.errors.map((e) => <Alert key={e.provider} type="warning" showIcon message={`${e.provider}: ${e.message}`} closable />)}
      {providers.length === 0 && <Alert type="info" showIcon message="尚未配置搜索来源。可在 设置 → 搜索 中添加 Jackett / Prowlarr (Torznab) 索引器或启用内置来源。" />}
      {res && <Typography.Text type="secondary">共 {res.results.length} 条结果，用时 {res.took_ms} ms</Typography.Text>}
      <Table<SearchResult>
        rowKey={(r) => (r.info_hash || r.title) + r.source}
        dataSource={res?.results || []}
        loading={loading}
        size="small"
        pagination={{ pageSize: 50, showSizeChanger: false }}
        scroll={{ x: 800 }}
        columns={[
          { title: '名称', dataIndex: 'title', render: (t, r) => <div><div style={{ wordBreak: 'break-all' }}>{t}</div><Space size={4} wrap>{r.source.split(', ').map(s => <Tag key={s}>{s}</Tag>)}{r.category && <Tag color="blue">{catLabel(r.category)}</Tag>}</Space></div> },
          { title: '大小', dataIndex: 'size', width: 100, sorter: (a, b) => a.size - b.size, render: (s) => s ? fmtBytes(s) : '-' },
          { title: '做种', dataIndex: 'seeders', width: 80, sorter: (a, b) => a.seeders - b.seeders, defaultSortOrder: 'descend', render: (s) => <span style={{ color: s > 10 ? '#52c41a' : s > 0 ? '#faad14' : '#ff4d4f' }}>{s}</span> },
          { title: '下载', dataIndex: 'leechers', width: 70, className: 'hide-mobile' },
          { title: '发布', dataIndex: 'published', width: 120, className: 'hide-mobile', render: (p) => p ? <Typography.Text type="secondary" style={{ fontSize: 12 }}>{String(p).slice(0, 16)}</Typography.Text> : '-' },
          {
            title: '操作', width: 130, fixed: 'right', render: (_, r) => (
              <Space>
                {isAdmin && <Button type="primary" size="small" icon={<DownloadOutlined />} loading={busy === r.title} onClick={() => download(r)} />}
                <Tooltip title="复制磁力/种子链接"><Button size="small" icon={<CopyOutlined />} onClick={() => copy(r)} /></Tooltip>
                {r.details && <Tooltip title="详情页"><Button size="small" icon={<LinkOutlined />} href={r.details} target="_blank" rel="noreferrer" /></Tooltip>}
              </Space>
            ),
          },
        ]}
      />
    </Space>
  )
}
