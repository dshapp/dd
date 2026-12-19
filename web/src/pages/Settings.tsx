import { useEffect, useState } from 'react'
import { Form, Input, InputNumber, Switch, Select, Button, Tabs, App, Space, Card, Spin, Typography, Table, Popconfirm, Modal, Alert } from 'antd'
import { PlusOutlined, MinusCircleOutlined } from '@ant-design/icons'
import { api } from '../api'
import type { PageProps } from '../App'

export default function Settings(_: PageProps) {
  const [cfg, setCfg] = useState<any>(null)
  const [saving, setSaving] = useState(false)
  const [form] = Form.useForm()
  const { message } = App.useApp()
  useEffect(() => { api('/settings').then((c) => { setCfg(c); form.setFieldsValue(toForm(c)) }) }, [])

  const save = async () => {
    setSaving(true)
    try {
      const v = form.getFieldsValue(true)
      const next = fromForm(cfg, v)
      const r = await api('/settings', { method: 'PUT', body: next })
      setCfg(next)
      message.success('已保存' + (r.restart_required.length ? `；以下修改需重启服务生效：${r.restart_required.join('、')}` : ''))
    } catch (e: any) { message.error(e.message) } finally { setSaving(false) }
  }
  if (!cfg) return <Spin />

  const tabs = [
    {
      key: 'dl', label: '下载', children: <>
        <Form.Item label="同时下载任务数" name={['aria2', 'max_concurrent']}><InputNumber min={1} max={50} /></Form.Item>
        <Form.Item label="单任务分片数 (split)" name={['aria2', 'split']} extra="HTTP/FTP 多连接分段下载，数值越大越快（受服务器限制）"><InputNumber min={1} max={64} /></Form.Item>
        <Form.Item label="单服务器最大连接数" name={['aria2', 'max_connection_per_server']}><InputNumber min={1} max={16} /></Form.Item>
        <Form.Item label="最小分片大小" name={['aria2', 'min_split_size']}><Input style={{ width: 120 }} /></Form.Item>
        <Form.Item label="全局下载限速" name={['aria2', 'max_download_limit']} extra="0 为不限，如 10M"><Input style={{ width: 120 }} /></Form.Item>
        <Form.Item label="全局上传限速" name={['aria2', 'max_upload_limit']}><Input style={{ width: 120 }} /></Form.Item>
        <Form.Item label="BT 分享率（达到后停止做种，0 = 下载完成即停止）" name={['aria2', 'seed_ratio']}><InputNumber min={0} step={0.1} /></Form.Item>
        <Form.Item label="BT Tracker 列表" name={['aria2', 'bt_trackers_text']}><Input.TextArea rows={4} /></Form.Item>
        <Form.Item label="下载代理" name={['aria2', 'all_proxy']} extra="如 http://127.0.0.1:7890"><Input /></Form.Item>
        <Form.Item label="磁盘最小剩余空间 (MB)" name={['library', 'min_free_space_mb']}><InputNumber min={0} /></Form.Item>
      </>,
    },
    {
      key: 'search', label: '搜索', children: <>
        <Form.Item label="内置来源" name={['search', 'builtin']}><Select mode="multiple" options={['nyaa', 'yts', 'apibay', '1337x'].map(v => ({ value: v, label: v }))} /></Form.Item>
        <Form.Item label="搜索 / AI 请求代理" name={['search', 'proxy']} extra="支持 http:// 和 socks5://"><Input /></Form.Item>
        <Form.Item label="超时 (ms)" name={['search', 'timeout_ms']}><InputNumber min={1000} step={1000} /></Form.Item>
        <Typography.Title level={5}>Torznab 索引器（Jackett / Prowlarr，覆盖数百个站点）</Typography.Title>
        <Form.List name={['search', 'torznab']}>
          {(fields, { add, remove }) => <>
            {fields.map((f) => (
              <Space key={f.key} align="baseline" wrap>
                <Form.Item name={[f.name, 'name']} rules={[{ required: true }]}><Input placeholder="名称" style={{ width: 120 }} /></Form.Item>
                <Form.Item name={[f.name, 'url']} rules={[{ required: true }]}><Input placeholder="http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api" style={{ width: 420 }} /></Form.Item>
                <Form.Item name={[f.name, 'api_key']}><Input.Password placeholder="API Key" style={{ width: 200 }} /></Form.Item>
                <Form.Item name={[f.name, 'enabled']} valuePropName="checked"><Switch /></Form.Item>
                <MinusCircleOutlined onClick={() => remove(f.name)} />
              </Space>
            ))}
            <Button icon={<PlusOutlined />} onClick={() => add({ enabled: true })}>添加索引器</Button>
          </>}
        </Form.List>
      </>,
    },
    {
      key: 'ai', label: 'AI 整理', children: <>
        <Form.Item label="下载完成后自动整理" name={['organize', 'auto']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="整理方式" name={['organize', 'move_mode']} extra="硬链接：不占额外空间且可继续做种（需同一磁盘）"><Select style={{ width: 200 }} options={[{ value: 'move', label: '移动' }, { value: 'hardlink', label: '硬链接' }, { value: 'copy', label: '复制' }]} /></Form.Item>
        <Form.Item label="启用 AI 分类" name={['ai', 'enabled']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="API 地址 (OpenAI 兼容)" name={['ai', 'base_url']} extra="DeepSeek: https://api.deepseek.com/v1 · OpenAI: https://api.openai.com/v1 · 本地 Ollama: http://127.0.0.1:11434/v1"><Input /></Form.Item>
        <Form.Item label="API Key" name={['ai', 'api_key']}><Input.Password /></Form.Item>
        <Form.Item label="模型" name={['ai', 'model']}><Input style={{ width: 240 }} /></Form.Item>
        <Form.Item label="总是使用 AI（否则仅当规则置信度低于阈值）" name={['ai', 'always']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="置信度阈值" name={['ai', 'threshold']}><InputNumber min={0} max={1} step={0.05} /></Form.Item>
        <Typography.Title level={5}>分类目录名称</Typography.Title>
        {Object.keys(cfg.organize.category_dirs).map((k) => <Form.Item key={k} label={k} name={['organize', 'category_dirs', k]}><Input style={{ width: 240 }} /></Form.Item>)}
      </>,
    },
    {
      key: 'share', label: '共享与播放', children: <>
        <Form.Item label="WebDAV (/dav)" name={['share', 'webdav']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="RSS 输出" name={['share', 'rss_feed']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="FTP 服务" name={['share', 'ftp', 'enabled']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="FTP 监听地址" name={['share', 'ftp', 'listen']}><Input style={{ width: 200 }} /></Form.Item>
        <Form.Item label="FTP 被动端口范围" name={['share', 'ftp', 'passive_ports']}><Input style={{ width: 200 }} /></Form.Item>
        <Form.Item label="SMB 共享" name={['share', 'smb', 'enabled']} valuePropName="checked" extra="Linux 使用 Samba(smbd)，macOS 使用系统文件共享，Windows 使用 net share；需要相应权限"><Switch /></Form.Item>
        <Form.Item label="SMB 共享名" name={['share', 'smb', 'share_name']}><Input style={{ width: 200 }} /></Form.Item>
        <Form.Item label="SMB 允许访客只读" name={['share', 'smb', 'guest']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="实时转码" name={['transcode', 'enabled']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="硬件加速" name={['transcode', 'hw_accel']}><Select style={{ width: 200 }} options={['auto', 'none', 'videotoolbox', 'nvenc', 'qsv', 'vaapi'].map(v => ({ value: v, label: v }))} /></Form.Item>
        <Form.Item label="最大同时转码数" name={['transcode', 'max_jobs']}><InputNumber min={1} max={8} /></Form.Item>
        <Form.Item label="生成缩略图" name={['transcode', 'thumbnails']} valuePropName="checked"><Switch /></Form.Item>
        <Form.Item label="RSS 订阅检查间隔（分钟）" name={['rss', 'interval_min']}><InputNumber min={5} /></Form.Item>
      </>,
    },
    {
      key: 'sys', label: '系统', children: <>
        <Form.Item label="运行模式" name="profile" extra="lowmem：适合 512MB 内存的 ARM 设备，减少并发并关闭转码"><Select style={{ width: 200 }} options={[{ value: '', label: '默认' }, { value: 'lowmem', label: '低内存 (lowmem)' }]} /></Form.Item>
        <Form.Item label="监听地址（重启生效）" name={['server', 'listen']}><Input style={{ width: 240 }} /></Form.Item>
        <Form.Item label="外部访问地址（用于 RSS 链接）" name={['server', 'public_url']}><Input placeholder="http://nas.local:8080" /></Form.Item>
        <Form.Item label="媒体库目录（重启生效）" name={['library', 'root']}><Input /></Form.Item>
        <Form.Item label="下载目录（重启生效）" name={['library', 'incoming']}><Input /></Form.Item>
        <Form.Item label="监听媒体库外部变化" name={['library', 'watch']} valuePropName="checked"><Switch /></Form.Item>
      </>,
    },
    { key: 'users', label: '用户', children: <Users /> },
  ]

  return (
    <Card>
      <Form form={form} layout="vertical" style={{ maxWidth: 900 }}>
        <Tabs items={tabs} />
      </Form>
      <Button type="primary" onClick={save} loading={saving} style={{ marginTop: 16 }}>保存设置</Button>
    </Card>
  )
}

function toForm(c: any) {
  return { ...c, aria2: { ...c.aria2, bt_trackers_text: (c.aria2.bt_trackers || []).join('\n') } }
}
function fromForm(orig: any, v: any) {
  const merged = deepMerge(structuredClone(orig), v)
  merged.aria2.bt_trackers = String(v.aria2?.bt_trackers_text ?? '').split(/[\n,]/).map((s: string) => s.trim()).filter(Boolean)
  delete merged.aria2.bt_trackers_text
  return merged
}
function deepMerge(a: any, b: any): any {
  for (const k of Object.keys(b || {})) {
    if (b[k] && typeof b[k] === 'object' && !Array.isArray(b[k]) && a[k] && typeof a[k] === 'object') a[k] = deepMerge(a[k], b[k])
    else if (b[k] !== undefined) a[k] = b[k]
  }
  return a
}

function Users() {
  const [rows, setRows] = useState<any[]>([])
  const [open, setOpen] = useState(false)
  const [pw, setPw] = useState(false)
  const [form] = Form.useForm()
  const [pwForm] = Form.useForm()
  const { message } = App.useApp()
  const load = () => api('/users').then(setRows)
  useEffect(() => { load() }, [])
  return (
    <Space direction="vertical" style={{ width: '100%' }}>
      <Alert type="info" showIcon message="账号同样用于 WebDAV / FTP 登录；只读用户（viewer）可浏览和播放但不能下载、删除或修改。" />
      <Space><Button icon={<PlusOutlined />} onClick={() => { form.resetFields(); setOpen(true) }}>添加 / 重置用户</Button><Button onClick={() => setPw(true)}>修改我的密码</Button></Space>
      <Table rowKey="name" size="small" dataSource={rows} pagination={false} columns={[
        { title: '用户名', dataIndex: 'name' },
        { title: '角色', dataIndex: 'role', render: (r) => r === 'admin' ? '管理员' : '只读' },
        { title: '', width: 80, render: (_, r) => <Popconfirm title="删除用户？" onConfirm={async () => { try { await api(`/users/${encodeURIComponent(r.name)}`, { method: 'DELETE' }); load() } catch (e: any) { message.error(e.message) } }}><Button size="small" danger>删除</Button></Popconfirm> },
      ]} />
      <Modal open={open} title="用户" onCancel={() => setOpen(false)} onOk={async () => { try { await api('/users', { body: await form.validateFields() }); setOpen(false); load() } catch (e: any) { e.message && message.error(e.message) } }} destroyOnHidden>
        <Form form={form} layout="vertical" initialValues={{ role: 'viewer' }} preserve={false}>
          <Form.Item name="name" label="用户名" rules={[{ required: true }]}><Input /></Form.Item>
          <Form.Item name="password" label="密码" rules={[{ required: true, min: 6 }]}><Input.Password /></Form.Item>
          <Form.Item name="role" label="角色"><Select options={[{ value: 'admin', label: '管理员' }, { value: 'viewer', label: '只读' }]} /></Form.Item>
        </Form>
      </Modal>
      <Modal open={pw} title="修改密码" onCancel={() => setPw(false)} onOk={async () => { try { await api('/auth/password', { body: await pwForm.validateFields() }); message.success('已修改'); setPw(false) } catch (e: any) { e.message && message.error(e.message) } }} destroyOnHidden>
        <Form form={pwForm} layout="vertical" preserve={false}>
          <Form.Item name="old" label="当前密码" rules={[{ required: true }]}><Input.Password /></Form.Item>
          <Form.Item name="new" label="新密码" rules={[{ required: true, min: 6 }]}><Input.Password /></Form.Item>
        </Form>
      </Modal>
    </Space>
  )
}
