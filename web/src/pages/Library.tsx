import { useCallback, useEffect, useState } from 'react'
import { Input, Segmented, Space, Pagination, Spin, Empty, Card, Row, Col, Statistic, Select, Typography, Tag } from 'antd'
import { api, Item, CATEGORIES, catLabel, fmtBytes, fmtDuration } from '../api'
import Preview, { PreviewTarget } from '../components/Preview'
import { Thumb, iconOf } from './Files'
import type { PageProps } from '../App'

export default function Library({ go }: PageProps) {
  const [cat, setCat] = useState('')
  const [kind, setKind] = useState('')
  const [q, setQ] = useState('')
  const [sort, setSort] = useState('')
  const [page, setPage] = useState(1)
  const [data, setData] = useState<{ items: Item[]; total: number }>({ items: [], total: 0 })
  const [stats, setStats] = useState<any>(null)
  const [loading, setLoading] = useState(false)
  const [preview, setPreview] = useState<PreviewTarget | null>(null)

  const load = useCallback(async () => {
    setLoading(true)
    try { setData(await api(`/library/items?category=${cat}&kind=${kind}&q=${encodeURIComponent(q)}&sort=${sort}&page=${page}&size=60`)) } finally { setLoading(false) }
  }, [cat, kind, q, sort, page])
  useEffect(() => { load() }, [load])
  useEffect(() => { api('/library/stats').then(setStats).catch(() => {}) }, [])

  const statOf = (k: string) => stats?.categories.find((c: any) => c.category === k)
  const list = data.items.filter(i => ['video', 'audio', 'image'].includes(i.kind)).map(i => ({ id: i.id, name: i.name, kind: i.kind }))

  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      {stats && <Row gutter={[12, 12]}>
        {CATEGORIES.filter(c => statOf(c.key)).map(c => (
          <Col key={c.key} xs={12} sm={8} md={6} lg={4}>
            <Card size="small" hoverable onClick={() => { setCat(c.key); setPage(1) }} style={cat === c.key ? { borderColor: '#3b6cf6' } : undefined}>
              <Statistic title={c.label} value={statOf(c.key).count} suffix={<Typography.Text type="secondary" style={{ fontSize: 12 }}>{fmtBytes(statOf(c.key).size)}</Typography.Text>} />
            </Card>
          </Col>
        ))}
      </Row>}
      <Space wrap>
        <Segmented value={cat} onChange={(v) => { setCat(v as string); setPage(1) }} options={[{ value: '', label: '全部' }, ...CATEGORIES.map(c => ({ value: c.key, label: c.label }))]} />
      </Space>
      <Space wrap>
        <Input.Search placeholder="搜索文件名/路径" allowClear onSearch={(v) => { setQ(v); setPage(1) }} style={{ width: 280 }} />
        <Select value={kind} onChange={(v) => { setKind(v); setPage(1) }} style={{ width: 120 }} options={[{ value: '', label: '所有类型' }, { value: 'video', label: '视频' }, { value: 'audio', label: '音频' }, { value: 'image', label: '图片' }, { value: 'book', label: '电子书' }, { value: 'document', label: '文档' }, { value: 'software', label: '安装包' }, { value: 'archive', label: '压缩包' }]} />
        <Select value={sort} onChange={setSort} style={{ width: 130 }} options={[{ value: '', label: '最新加入' }, { value: 'name', label: '名称' }, { value: 'size', label: '大小' }, { value: 'mtime', label: '修改时间' }]} />
      </Space>
      <Spin spinning={loading}>
        {data.items.length === 0 ? <Empty description="媒体库为空，下载完成的资源会自动整理到这里" /> : (
          <div className="grid">
            {data.items.map((i) => (
              <div key={i.id} className="tile" title={i.rel_path} onClick={() => ['video', 'audio', 'image', 'document', 'book'].includes(i.kind) ? setPreview({ id: i.id, name: i.name, kind: i.kind }) : go('files', i.rel_path.split('/').slice(0, -1).join('/'))}>
                <div className="thumb">{['video', 'image', 'audio'].includes(i.kind) ? <Thumb id={i.id} fallback={iconOf(i.kind)} /> : iconOf(i.kind)}</div>
                <div className="name">{i.rel_path.split('/').slice(-2, -1)[0] || i.name}</div>
                <div className="name" style={{ paddingTop: 0, opacity: 0.65 }}>
                  {i.category && <Tag style={{ fontSize: 10 }}>{catLabel(i.category)}</Tag>}
                  {i.duration ? fmtDuration(i.duration) : fmtBytes(i.size)}
                </div>
              </div>
            ))}
          </div>
        )}
      </Spin>
      <Pagination current={page} total={data.total} pageSize={60} showSizeChanger={false} onChange={setPage} showTotal={(t) => `共 ${t} 个文件`} />
      <Preview target={preview} list={list.filter(x => preview && (x.kind === preview.kind))} onClose={() => setPreview(null)} onNavigate={setPreview} />
    </Space>
  )
}
