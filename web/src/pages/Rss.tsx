import { useEffect, useState } from 'react'
import { Table, Button, Space, Modal, Form, Input, Switch, App, Tag, Card, Typography, Select, Popconfirm } from 'antd'
import { PlusOutlined, CopyOutlined } from '@ant-design/icons'
import { api, CATEGORIES } from '../api'
import type { PageProps } from '../App'

export default function Rss({ isAdmin }: PageProps) {
  const [rows, setRows] = useState<any[]>([])
  const [edit, setEdit] = useState<any>(null)
  const [feedCat, setFeedCat] = useState('')
  const [feedToken, setFeedToken] = useState('')
  const [form] = Form.useForm()
  const { message } = App.useApp()
  const load = () => api('/rss').then(setRows).catch((e) => message.error(e.message))
  useEffect(() => { load(); api('/auth/feed-token').then((r) => setFeedToken(r.token)) }, [])

  const save = async () => {
    const v = await form.validateFields()
    try {
      if (edit.id) await api(`/rss/${edit.id}`, { method: 'PUT', body: { ...edit, ...v } })
      else await api('/rss', { body: v })
      setEdit(null); load()
    } catch (e: any) { message.error(e.message) }
  }
  const feedUrl = `${location.origin}/rss/library.xml?token=${feedToken}${feedCat ? '&category=' + feedCat : ''}`

  return (
    <Space direction="vertical" style={{ width: '100%' }} size="middle">
      <Card size="small" title="媒体库 RSS 输出（可用于播客客户端 / 下载器 / 阅读器订阅新入库资源）">
        <Space wrap>
          <Select value={feedCat} onChange={setFeedCat} style={{ width: 120 }} options={[{ value: '', label: '全部分类' }, ...CATEGORIES.map(c => ({ value: c.key, label: c.label }))]} />
          <Typography.Text className="mono" copyable={{ text: feedUrl, icon: <CopyOutlined /> }}>{feedUrl.slice(0, 80)}…</Typography.Text>
        </Space>
      </Card>
      <Card size="small" title="RSS 订阅自动下载" extra={isAdmin && <Button type="primary" icon={<PlusOutlined />} onClick={() => { form.resetFields(); form.setFieldsValue({ enabled: true }); setEdit({}) }}>添加订阅</Button>}>
        <Typography.Paragraph type="secondary">订阅种子站/Torznab 的 RSS，新条目标题匹配过滤正则时自动下载。首次检查只记录现有条目，不会批量下载历史内容。</Typography.Paragraph>
        <Table rowKey="id" size="small" dataSource={rows} pagination={false} scroll={{ x: 700 }} columns={[
          { title: '名称', dataIndex: 'name' },
          { title: '地址', dataIndex: 'url', render: (u) => <span className="mono">{u}</span> },
          { title: '过滤', dataIndex: 'filter', render: (f) => f ? <code>{f}</code> : '全部' },
          { title: '状态', render: (_, r) => <Space direction="vertical" size={0}>{r.enabled ? <Tag color="green">启用</Tag> : <Tag>停用</Tag>}{r.last_error && <Typography.Text type="danger" style={{ fontSize: 12 }}>{r.last_error}</Typography.Text>}<Typography.Text type="secondary" style={{ fontSize: 12 }}>{r.last_checked ? new Date(r.last_checked).toLocaleString() : '未检查'}</Typography.Text></Space> },
          isAdmin ? { title: '操作', width: 200, render: (_: any, r: any) => <Space>
            <Button size="small" onClick={async () => { try { const x = await api(`/rss/${r.id}/check`, { method: 'POST' }); message.success(`新增 ${x.added} 个任务`); load() } catch (e: any) { message.error(e.message) } }}>立即检查</Button>
            <Button size="small" onClick={() => { form.setFieldsValue(r); setEdit(r) }}>编辑</Button>
            <Popconfirm title="删除订阅？" onConfirm={async () => { await api(`/rss/${r.id}`, { method: 'DELETE' }); load() }}><Button size="small" danger>删除</Button></Popconfirm>
          </Space> } : {},
        ]} />
      </Card>
      <Modal open={!!edit} title={edit?.id ? '编辑订阅' : '添加订阅'} onCancel={() => setEdit(null)} onOk={save} destroyOnHidden>
        <Form form={form} layout="vertical">
          <Form.Item name="name" label="名称" rules={[{ required: true }]}><Input /></Form.Item>
          <Form.Item name="url" label="RSS 地址" rules={[{ required: true, type: 'url' }]}><Input placeholder="https://nyaa.si/?page=rss&q=..." /></Form.Item>
          <Form.Item name="filter" label="标题过滤正则（不区分大小写，留空全部下载）"><Input placeholder="例如 1080p.*(简|CHS)" /></Form.Item>
          <Form.Item name="enabled" label="启用" valuePropName="checked"><Switch /></Form.Item>
        </Form>
      </Modal>
    </Space>
  )
}
