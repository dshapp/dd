import { Button, Card, Form, Input, Typography, App } from 'antd'
import { useState } from 'react'
import { api, auth } from '../api'

export default function Login({ onLogin }: { onLogin: (m: { user: string; role: string }) => void }) {
  const [loading, setLoading] = useState(false)
  const { message } = App.useApp()
  const submit = async (v: { username: string; password: string }) => {
    setLoading(true)
    try {
      const r = await api('/auth/login', { body: v })
      auth.set(r.token)
      onLogin({ user: r.user, role: r.role })
    } catch (e: any) {
      message.error(e.status === 401 ? '用户名或密码错误' : e.message)
    } finally { setLoading(false) }
  }
  return (
    <div style={{ minHeight: '100%', display: 'flex', alignItems: 'center', justifyContent: 'center', background: 'linear-gradient(135deg,#1e3c72,#2a5298)' }}>
      <Card style={{ width: 360 }}>
        <Typography.Title level={3} style={{ textAlign: 'center' }}>📦 ResHub</Typography.Title>
        <Typography.Paragraph type="secondary" style={{ textAlign: 'center' }}>资源检索 · 下载 · 整理 · 播放</Typography.Paragraph>
        <Form onFinish={submit} layout="vertical" initialValues={{ username: 'admin' }}>
          <Form.Item name="username" label="用户名" rules={[{ required: true }]}><Input autoFocus /></Form.Item>
          <Form.Item name="password" label="密码" rules={[{ required: true }]} extra="首次启动的管理员密码见数据目录 initial_admin_password.txt">
            <Input.Password />
          </Form.Item>
          <Button type="primary" htmlType="submit" block loading={loading}>登录</Button>
        </Form>
      </Card>
    </div>
  )
}
