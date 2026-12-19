import { useEffect, useState } from 'react'
import { Layout, Menu, Button, Dropdown, Spin, Grid, Drawer } from 'antd'
import { SearchOutlined, CloudDownloadOutlined, FolderOpenOutlined, AppstoreOutlined, HistoryOutlined, WifiOutlined, SettingOutlined, DashboardOutlined, UserOutlined, MenuOutlined } from '@ant-design/icons'
import { api, auth, setUnauthorizedHandler } from './api'
import { disconnect } from './ws'
import Login from './pages/Login'
import SearchPage from './pages/Search'
import Downloads from './pages/Downloads'
import Files from './pages/Files'
import Library from './pages/Library'
import OrganizeLog from './pages/OrganizeLog'
import Rss from './pages/Rss'
import Settings from './pages/Settings'
import Status from './pages/Status'

const PAGES: Record<string, { label: string; icon: React.ReactNode; el: (p: PageProps) => React.ReactNode; admin?: boolean }> = {
  search: { label: '资源搜索', icon: <SearchOutlined />, el: (p) => <SearchPage {...p} /> },
  downloads: { label: '下载任务', icon: <CloudDownloadOutlined />, el: (p) => <Downloads {...p} /> },
  library: { label: '媒体库', icon: <AppstoreOutlined />, el: (p) => <Library {...p} /> },
  files: { label: '文件管理', icon: <FolderOpenOutlined />, el: (p) => <Files {...p} /> },
  organize: { label: '整理记录', icon: <HistoryOutlined />, el: (p) => <OrganizeLog {...p} /> },
  rss: { label: 'RSS 订阅', icon: <WifiOutlined />, el: (p) => <Rss {...p} /> },
  status: { label: '系统状态', icon: <DashboardOutlined />, el: (p) => <Status {...p} /> },
  settings: { label: '设置', icon: <SettingOutlined />, el: (p) => <Settings {...p} />, admin: true },
}

export type PageProps = { isAdmin: boolean; go: (page: string, arg?: string) => void; arg?: string }

function parseHash() {
  const h = location.hash.replace(/^#\/?/, '')
  const [page, ...rest] = h.split('/')
  return { page: PAGES[page] ? page : 'search', arg: rest.length ? decodeURIComponent(rest.join('/')) : undefined }
}

export default function App() {
  const [me, setMe] = useState<{ user: string; role: string } | null | undefined>(undefined)
  const [route, setRoute] = useState(parseHash())
  const [drawer, setDrawer] = useState(false)
  const screens = Grid.useBreakpoint()

  useEffect(() => {
    setUnauthorizedHandler(() => { disconnect(); setMe(null) })
    if (!auth.token) { setMe(null); return }
    api('/auth/me').then(setMe).catch(() => setMe(null))
  }, [])
  useEffect(() => {
    const f = () => setRoute(parseHash())
    window.addEventListener('hashchange', f)
    return () => window.removeEventListener('hashchange', f)
  }, [])

  if (me === undefined) return <Spin style={{ margin: 80, display: 'block' }} />
  if (!me) return <Login onLogin={(m) => setMe(m)} />

  const isAdmin = me.role === 'admin'
  const go = (page: string, arg?: string) => { location.hash = '#/' + page + (arg !== undefined ? '/' + encodeURIComponent(arg) : '') ; setDrawer(false) }
  const items = Object.entries(PAGES).filter(([, p]) => !p.admin || isAdmin).map(([k, p]) => ({ key: k, icon: p.icon, label: p.label }))
  const menu = <Menu theme="dark" mode="inline" selectedKeys={[route.page]} items={items} onClick={(e) => go(e.key)} />
  const mobile = !screens.md
  const page = PAGES[route.page]

  return (
    <Layout style={{ minHeight: '100%' }}>
      {!mobile && (
        <Layout.Sider width={200} style={{ position: 'sticky', top: 0, height: '100vh' }}>
          <div className="logo">📦 ResHub</div>
          {menu}
        </Layout.Sider>
      )}
      <Drawer open={drawer} onClose={() => setDrawer(false)} placement="left" width={220} styles={{ body: { padding: 0, background: '#001529' } }} closable={false}>
        <div className="logo">📦 ResHub</div>
        {menu}
      </Drawer>
      <Layout>
        <Layout.Header style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', padding: '0 16px', position: 'sticky', top: 0, zIndex: 10 }}>
          <div style={{ color: '#fff', fontSize: 16, display: 'flex', alignItems: 'center', gap: 12 }}>
            {mobile && <Button type="text" icon={<MenuOutlined style={{ color: '#fff' }} />} onClick={() => setDrawer(true)} />}
            {page.label}
          </div>
          <Dropdown menu={{ items: [{ key: 'logout', label: '退出登录' }], onClick: () => { auth.clear(); disconnect(); setMe(null) } }}>
            <Button type="text" style={{ color: '#fff' }} icon={<UserOutlined />}>{me.user}{isAdmin ? '' : '（只读）'}</Button>
          </Dropdown>
        </Layout.Header>
        <Layout.Content>
          <div className="page">{page.el({ isAdmin, go, arg: route.arg })}</div>
        </Layout.Content>
      </Layout>
    </Layout>
  )
}
