import { useEffect, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { CloudDownload, FolderOpen, LayoutGrid, LogOut, Monitor, Moon, Rss, Search, Settings, Sun, User, X } from 'lucide-react'
import { api, auth, setUnauthorizedHandler } from './api'
import { disconnect, useEvents } from './ws'
import { cn, Kbd, Menu, Spinner, usePersisted } from './ui'
import Login from './pages/Login'
import Downloads from './pages/Downloads'
import Files from './pages/Files'
import Library, { libraryView } from './pages/Library'
import RssPage from './pages/Rss'
import SettingsPage from './pages/Settings'
import GlobalSearch from './components/GlobalSearch'

export type PageProps = { isAdmin: boolean; go: (page: string, arg?: string) => void; arg?: string; search?: (q: string) => void }
// nav: the nav entry this page belongs to (pages without their own entry set it and are hidden from the nav)
type PageDef = { label: string; icon: ReactNode; el: (p: PageProps) => ReactNode; admin?: boolean; nav?: string }

const DEFAULT_PAGE = 'downloads'
const PAGES: Record<string, PageDef> = {
  downloads: { label: '下载', icon: <CloudDownload />, el: (p) => <Downloads {...p} /> },
  // 媒体库 and 文件 are one section with two views (media grid / folder browser), switched inside the page
  library: { label: '媒体库', icon: <LayoutGrid />, el: (p) => <Library {...p} /> },
  files: { label: '文件', icon: <FolderOpen />, el: (p) => <Files {...p} />, nav: 'library' },
  // RSS auto-download is an add-on of downloading: reachable from the downloads page and the account menu
  rss: { label: 'RSS 订阅', icon: <Rss />, el: (p) => <RssPage {...p} />, nav: 'downloads' },
  settings: { label: '设置', icon: <Settings />, el: (p) => <SettingsPage {...p} />, admin: true },
}

function parseHash() {
  const h = location.hash.replace(/^#\/?/, '')
  const [page, ...rest] = h.split('/')
  return { page: PAGES[page] ? page : DEFAULT_PAGE, arg: rest.length ? decodeURIComponent(rest.join('/')) : undefined }
}

type Theme = 'system' | 'light' | 'dark'
function applyTheme(t: Theme) {
  const dark = t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.classList.toggle('dark', dark)
}

export default function App() {
  const [me, setMe] = useState<{ user: string; role: string } | null | undefined>(undefined)
  const [route, setRoute] = useState(parseHash())
  const [theme, setTheme] = usePersisted<Theme>('reshub_theme', 'system')
  const [activeDl, setActiveDl] = useState(0)
  // global search: the input lives in the top bar, results replace the page content while open
  const [q, setQ] = useState('')
  const [search, setSearch] = useState<{ open: boolean; query: string; nonce: number }>({ open: false, query: '', nonce: 0 })
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    applyTheme(theme)
    const mq = matchMedia('(prefers-color-scheme: dark)')
    const f = () => applyTheme(theme)
    mq.addEventListener('change', f)
    return () => mq.removeEventListener('change', f)
  }, [theme])
  useEffect(() => {
    setUnauthorizedHandler(() => { disconnect(); setMe(null) })
    if (!auth.token) { setMe(null); return }
    api('/auth/me').then(setMe).catch(() => setMe(null))
  }, [])
  useEffect(() => {
    const f = () => { setRoute(parseHash()); setSearch((s) => ({ ...s, open: false })); window.scrollTo({ top: 0 }) }
    window.addEventListener('hashchange', f)
    return () => window.removeEventListener('hashchange', f)
  }, [])
  // "/" or Ctrl/Cmd+K focuses the search box from anywhere
  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      const el = document.activeElement as HTMLElement | null
      const typing = el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable)
      if ((e.key === 'k' && (e.metaKey || e.ctrlKey)) || (e.key === '/' && !typing)) { e.preventDefault(); inputRef.current?.focus(); inputRef.current?.select() }
    }
    window.addEventListener('keydown', f)
    return () => window.removeEventListener('keydown', f)
  }, [])
  useEvents((ev) => { if (ev.type === 'tasks') setActiveDl(ev.tasks.filter((t: any) => t.status === 'active').length) })

  if (me === undefined) return <div className="flex h-full items-center justify-center"><Spinner className="size-7" /></div>
  if (!me) return <Login onLogin={setMe} />

  const isAdmin = me.role === 'admin'
  const go = (page: string, arg?: string) => {
    setSearch((s) => ({ ...s, open: false }))
    location.hash = '#/' + page + (arg !== undefined && arg !== '' ? '/' + encodeURIComponent(arg) : '')
  }
  const entries = Object.entries(PAGES).filter(([, p]) => !p.nav && (!p.admin || isAdmin))
  const pageKey = PAGES[route.page].admin && !isAdmin ? DEFAULT_PAGE : route.page
  const page = PAGES[pageKey]
  const navKey = page.nav || pageKey
  // the 媒体库 entry reopens whichever view (media / files) was used last
  const hrefOf = (k: string) => '#/' + (k === 'library' ? libraryView() : k)
  const logout = () => { auth.clear(); disconnect(); setMe(null) }
  const themeIcon = theme === 'dark' ? <Moon /> : theme === 'light' ? <Sun /> : <Monitor />
  const themeLabel = theme === 'system' ? '跟随系统' : theme === 'light' ? '浅色' : '深色'
  const nextTheme = () => setTheme(theme === 'system' ? 'light' : theme === 'light' ? 'dark' : 'system')
  const hideTopSearch = pageKey === 'downloads' && !search.open
  const badge = (k: string) => k === 'downloads' && activeDl > 0 ? activeDl : 0

  const runSearch = (term: string) => {
    setQ(term)
    if (!term.trim()) { setSearch((s) => ({ ...s, open: true })); return }
    setSearch((s) => ({ open: true, query: term.trim(), nonce: s.nonce + 1 }))
    inputRef.current?.blur()
    window.scrollTo({ top: 0 })
  }
  const closeSearch = () => { setSearch((s) => ({ ...s, open: false })); inputRef.current?.blur() }
  const navClick = (k: string) => (e: React.MouseEvent) => { if (k === navKey) { e.preventDefault(); closeSearch() } }

  return (
    <div className="flex min-h-full flex-col">
      <header className="pt-safe sticky top-0 z-30 border-b border-line bg-surface/85 backdrop-blur-lg">
        <div className="mx-auto flex h-14 w-full max-w-[1500px] items-center gap-2 px-3 sm:px-5 md:gap-3 md:px-8">
          <a href={'#/' + DEFAULT_PAGE} onClick={navClick(DEFAULT_PAGE)} className="flex shrink-0 items-center gap-2.5 md:mr-2">
            <Logo />
            <span className="hidden text-[17px] font-semibold tracking-tight lg:block">ResHub</span>
          </a>
          <nav className="hidden items-center gap-0.5 md:flex">
            {entries.map(([k, p]) => <NavLink key={k} href={hrefOf(k)} onClick={navClick(k)} active={!search.open && navKey === k} icon={p.icon} label={p.label} badge={badge(k)} />)}
          </nav>

          {/* the downloads page has its own link/search box; avoid a second one competing for attention */}
          <div className={cn('flex-1', !hideTopSearch && 'hidden')} />
          <form className={cn('relative min-w-0 flex-1 md:ml-auto md:max-w-md', hideTopSearch && 'hidden')} onSubmit={(e) => { e.preventDefault(); runSearch(q) }}>
            <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted" />
            <input ref={inputRef} value={q} onChange={(e) => setQ(e.target.value)} onFocus={() => setSearch((s) => ({ ...s, open: true }))}
              onKeyDown={(e) => { if (e.key === 'Escape') closeSearch() }}
              placeholder="搜索资源，找到即可下载" enterKeyHint="search" type="search" aria-label="搜索"
              className="peer h-9 w-full rounded-lg border border-line bg-surface-2/70 pl-9 pr-9 text-[15px] outline-none transition placeholder:text-muted/80 focus:border-primary focus:bg-surface focus:ring-3 focus:ring-primary/15 sm:text-sm [&::-webkit-search-cancel-button]:hidden" />
            {q ? <button type="button" onClick={() => { setQ(''); inputRef.current?.focus() }} className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-1 text-muted hover:text-fg" aria-label="清除"><X className="size-4" /></button>
              : <span className="pointer-events-none absolute right-2.5 top-1/2 hidden -translate-y-1/2 peer-focus:hidden md:block"><Kbd>/</Kbd></span>}
          </form>
          {search.open && <button onClick={closeSearch} className="shrink-0 rounded-lg px-2 text-sm text-muted hover:text-fg md:hidden">取消</button>}

          <Menu items={[
            { label: me.user + (isAdmin ? '（管理员）' : '（只读）'), icon: <User />, onClick: () => {} },
            { label: 'RSS 订阅', icon: <Rss />, onClick: () => go('rss'), divider: true },
            { label: '外观：' + themeLabel, icon: themeIcon, onClick: nextTheme },
            { label: '退出登录', icon: <LogOut />, onClick: logout, danger: true, divider: true },
          ]} trigger={(open) => (
            <button onClick={open} className={cn('size-9 shrink-0 items-center justify-center rounded-lg hover:bg-surface-2', search.open ? 'hidden md:flex' : 'flex')} aria-label="账户" title={me.user}>
              <span className="flex size-7 items-center justify-center rounded-full bg-primary-soft text-xs font-semibold text-primary">{me.user[0]?.toUpperCase()}</span>
            </button>
          )} />
        </div>
        {/* mobile: nav as a second row */}
        <nav className="no-scrollbar flex gap-1 overflow-x-auto px-3 pb-2 md:hidden">
          {entries.map(([k, p]) => <NavLink key={k} href={hrefOf(k)} onClick={navClick(k)} active={!search.open && navKey === k} icon={p.icon} label={p.label} badge={badge(k)} />)}
        </nav>
      </header>

      <main className="mx-auto w-full max-w-[1500px] flex-1 px-3 pb-24 pt-4 sm:px-5 md:px-8 md:pb-10 md:pt-6">
        {/* keep the page mounted while searching so its state survives */}
        <div className={cn(search.open && 'hidden')}>{page.el({ isAdmin, go, arg: route.arg, search: runSearch })}</div>
        {search.open && <GlobalSearch query={search.query} nonce={search.nonce} isAdmin={isAdmin} go={go} onPick={runSearch} onClose={closeSearch} />}
      </main>
    </div>
  )
}

function NavLink({ href, active, icon, label, badge, onClick }: { href: string; active: boolean; icon: ReactNode; label: string; badge: number; onClick: (e: React.MouseEvent) => void }) {
  return (
    <a href={href} onClick={onClick}
      className={cn('relative flex h-8 shrink-0 items-center gap-2 rounded-lg px-3 text-sm font-medium transition-colors md:h-9 [&_svg]:size-4',
        active ? 'bg-primary-soft text-primary' : 'text-muted hover:bg-surface-2 hover:text-fg')}>
      {icon}{label}
      {badge > 0 && <span className="flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-primary px-1 text-[11px] text-white">{badge}</span>}
    </a>
  )
}

export function Logo({ small }: { small?: boolean }) {
  return (
    <span className={cn('flex shrink-0 items-center justify-center rounded-lg bg-primary text-white shadow-sm shadow-primary/30', small ? 'size-7' : 'size-8')}>
      <svg viewBox="0 0 24 24" className={small ? 'size-4' : 'size-[18px]'} fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round"><path d="M6 7h12M6 12h12M6 17h7" /></svg>
    </span>
  )
}