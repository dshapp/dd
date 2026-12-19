import { useEffect, useState } from 'react'
import { Card, Descriptions, Tag, Space, Progress, Typography, Row, Col, Spin, Button, App } from 'antd'
import { CheckCircleFilled, CloseCircleFilled, ReloadOutlined } from '@ant-design/icons'
import { api, fmtBytes } from '../api'
import type { PageProps } from '../App'

const ok = (b: any, text?: string) => b ? <Tag icon={<CheckCircleFilled />} color="success">{text || '正常'}</Tag> : <Tag icon={<CloseCircleFilled />} color="error">{text || '不可用'}</Tag>

function Disk({ d }: { d: any }) {
  if (!d?.total) return <span>-</span>
  const used = d.total - d.free
  return <div style={{ minWidth: 200 }}><Progress percent={Math.round(used * 100 / d.total)} size="small" /><Typography.Text type="secondary" style={{ fontSize: 12 }}>可用 {fmtBytes(d.free)} / 共 {fmtBytes(d.total)}</Typography.Text></div>
}

export default function Status({ isAdmin }: PageProps) {
  const [s, setS] = useState<any>(null)
  const { message } = App.useApp()
  const load = () => api('/system/status').then(setS).catch((e) => message.error(e.message))
  useEffect(() => { load(); const t = setInterval(load, 5000); return () => clearInterval(t) }, [])
  if (!s) return <Spin />
  const host = location.hostname
  const up = Math.floor(s.uptime / 3600) + ' 小时 ' + Math.floor((s.uptime % 3600) / 60) + ' 分'
  return (
    <Row gutter={[16, 16]}>
      <Col xs={24} lg={12}>
        <Card title="服务" size="small" extra={<Button size="small" icon={<ReloadOutlined />} onClick={load} />}>
          <Descriptions column={1} size="small" items={[
            { key: 'v', label: '版本', children: `ResHub ${s.version} · ${s.os}/${s.arch} · ${s.profile || 'default'}` },
            { key: 'u', label: '运行时间', children: up },
            { key: 'a', label: '下载引擎 aria2', children: <Space direction="vertical" size={0}>{ok(s.aria2.running, s.aria2.running ? 'aria2 ' + (s.aria2.version || '') : '未运行')}{s.aria2.error && <Typography.Text type="danger">{s.aria2.error}</Typography.Text>}</Space> },
            { key: 'f', label: 'FFmpeg', children: <Space wrap>{ok(s.ffmpeg.path, s.ffmpeg.path ? 'ffmpeg' : '未安装')}{ok(s.ffmpeg.transcode, s.ffmpeg.transcode ? '实时转码可用' : '转码不可用')}{s.ffmpeg.hw_encoder && <Tag color="purple">硬件编码 {s.ffmpeg.hw_encoder}</Tag>}</Space> },
            { key: 'ai', label: 'AI 分类', children: s.ai.enabled ? <Tag color="purple">{s.ai.model}</Tag> : <Tag>未启用（规则分类）</Tag> },
            { key: 's', label: '搜索来源', children: <Space wrap>{s.search.providers.map((p: string) => <Tag key={p}>{p}</Tag>)}</Space> },
            { key: 't', label: '活动任务', children: s.active_tasks },
          ]} />
        </Card>
      </Col>
      <Col xs={24} lg={12}>
        <Card title="存储" size="small">
          <Descriptions column={1} size="small" items={[
            { key: 'l', label: '媒体库', children: <div><div className="mono">{s.library.root}</div><div>{s.library.files} 个文件 · {fmtBytes(s.library.bytes)}</div><Disk d={s.library.disk} /></div> },
            { key: 'i', label: '下载目录', children: <div><div className="mono">{s.incoming.path}</div><Disk d={s.incoming} /></div> },
          ]} />
        </Card>
      </Col>
      <Col xs={24}>
        <Card title="访问方式" size="small">
          <Descriptions column={1} size="small" bordered items={[
            { key: 'h', label: 'HTTP 直链', children: <span className="mono">{location.origin}/files/&lt;路径&gt;?token=…（支持 Range 断点/拖动）</span> },
            { key: 'w', label: 'WebDAV', children: s.shares.webdav ? <Space direction="vertical" size={0}><Typography.Text className="mono" copyable>{location.origin + s.shares.webdav}</Typography.Text><Typography.Text type="secondary">使用 ResHub 账号登录；Finder「连接服务器」、Windows「映射网络驱动器」、Infuse / VLC / Kodi 均可直接挂载播放{isAdmin ? '' : '（只读）'}</Typography.Text></Space> : <Tag>已关闭</Tag> },
            { key: 'f', label: 'FTP', children: s.shares.ftp ? <Typography.Text className="mono" copyable>{`ftp://${host}:${s.shares.ftp.split(':').pop()}`}</Typography.Text> : <Tag>已关闭（设置中开启）</Tag> },
            { key: 's', label: 'SMB', children: s.shares.smb.enabled ? <Space direction="vertical" size={0}>{ok(s.shares.smb.running, s.shares.smb.backend)}<span className="mono">{(s.shares.smb.url || '').replace('<host>', host)}</span><Typography.Text type="secondary">{s.shares.smb.message}</Typography.Text></Space> : <Tag>已关闭（设置中开启）</Tag> },
            { key: 'r', label: 'RSS', children: s.shares.rss ? <span>见「RSS 订阅」页面获取带令牌的订阅地址</span> : <Tag>已关闭</Tag> },
          ]} />
        </Card>
      </Col>
    </Row>
  )
}
