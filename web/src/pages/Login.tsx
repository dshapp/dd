import { useState } from 'react'
import { Lock, User } from 'lucide-react'
import { api, auth } from '../api'
import { Button, Input } from '../ui'
import { Logo } from '../App'

export default function Login({ onLogin }: { onLogin: (m: { user: string; role: string }) => void }) {
  const [username, setUsername] = useState('admin')
  const [password, setPassword] = useState('')
  const [loading, setLoading] = useState(false)
  const [err, setErr] = useState('')
  const submit = async (e: React.FormEvent) => {
    e.preventDefault()
    setLoading(true); setErr('')
    try {
      const r = await api('/auth/login', { body: { username, password } })
      auth.set(r.token)
      onLogin({ user: r.user, role: r.role })
    } catch (e: any) {
      setErr(e.status === 401 ? '用户名或密码错误' : e.message)
    } finally { setLoading(false) }
  }
  return (
    <div className="relative flex min-h-full items-center justify-center overflow-hidden px-5 py-10">
      <div className="pointer-events-none absolute -top-40 left-1/2 h-[520px] w-[820px] -translate-x-1/2 rounded-full bg-primary/20 blur-3xl" />
      <form onSubmit={submit} className="relative w-full max-w-sm">
        <div className="mb-8 flex flex-col items-center text-center">
          <div className="scale-150"><Logo /></div>
          <h1 className="mt-6 text-2xl font-semibold tracking-tight">登录 ResHub</h1>
          <p className="mt-1.5 text-sm text-muted">资源检索 · 下载 · 整理 · 播放</p>
        </div>
        <div className="space-y-3 rounded-2xl border border-line bg-surface p-5 shadow-xl shadow-black/5">
          <Input icon={<User className="size-4" />} value={username} onChange={(e) => setUsername(e.target.value)} placeholder="用户名" autoComplete="username" autoCapitalize="off" />
          <Input icon={<Lock className="size-4" />} type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="密码" autoComplete="current-password" autoFocus />
          {err && <p className="text-sm text-danger">{err}</p>}
          <Button type="submit" variant="primary" size="lg" className="w-full" loading={loading} disabled={!password}>登录</Button>
        </div>
        <p className="mt-4 text-center text-xs text-muted">首次启动的管理员密码在数据目录的 initial_admin_password.txt</p>
      </form>
    </div>
  )
}
