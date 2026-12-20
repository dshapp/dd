import { useEffect, useMemo, useState } from 'react'
import type { ReactNode } from 'react'
import { CircleCheck, CircleX, Copy, Cpu, Download, Plus, Search, Server, Shield, Sparkles, Trash2, Users as UsersIcon, Wand2 } from 'lucide-react'
import { api, copyText, fmtBytes } from '../api'
import { Badge, Button, Card, cn, Field, IconButton, Input, Modal, PageHeader, Progress, Select, Spinner, Switch, Textarea, toast, useDialogs, useInterval } from '../ui'
import type { PageProps } from '../App'

type Cfg = any
const TABS: { key: string; label: string; icon: ReactNode }[] = [
  { key: 'download', label: '下载', icon: <Download /> },
  { key: 'search', label: '搜索', icon: <Search /> },
  { key: 'organize', label: 'AI 整理', icon: <Sparkles /> },
  { key: 'share', label: '共享与播放', icon: <Server /> },
  { key: 'system', label: '系统', icon: <Cpu /> },
  { key: 'users', label: '用户', icon: <UsersIcon /> },
]

/** get/set helpers for nested config paths like "aria2.split" */
function get(o: any, p: string) { return p.split('.').reduce((a, k) => a?.[k], o) }
function set(o: any, p: string, v: any) {
  const c = structuredClone(o); const ks = p.split('.'); let cur = c
  ks.slice(0, -1).forEach((k) => { cur[k] = cur[k] ?? {}; cur = cur[k] })
  cur[ks.at(-1)!] = v; return c
}

export default function Settings({ arg, go }: PageProps) {
  const tab = TABS.some((t) => t.key === arg) ? arg! : 'download'
  const [orig, setOrig] = useState<Cfg>(null)
  const [cfg, setCfg] = useState<Cfg>(null)
  const [saving, setSaving] = useState(false)
  const [st, setSt] = useState<any>(null)
  const [catalog, setCatalog] = useState<{ name: string; label: string; note: string }[]>([])
  useEffect(() => { api('/search/builtin').then(setCatalog).catch(() => {}) }, [])
  const [engineKinds, setEngineKinds] = useState<{ kind: string; label: string }[]>([])
  useEffect(() => { api('/search/engines').then(setEngineKinds).catch(() => {}) }, [])
  useEffect(() => { api('/settings').then((c) => { setOrig(c); setCfg(c) }).catch((e) => toast.error(e.message)) }, [])
  // live system status, shown next to the settings it belongs to
  const loadStatus = () => api('/system/status').then(setSt).catch(() => {})
  useEffect(() => { loadStatus() }, [])
  useInterval(loadStatus, 5000)
  const dirty = useMemo(() => JSON.stringify(cfg) !== JSON.stringify(orig), [cfg, orig])

  const save = async () => {
    setSaving(true)
    try {
      const r = await api('/settings', { method: 'PUT', body: cfg })
      setOrig(cfg)
      loadStatus()
      toast.success(r.restart_required.length ? `已保存，${r.restart_required.join('、')} 需重启服务后生效` : '设置已保存')
    } catch (e: any) { toast.error(e.message) } finally { setSaving(false) }
  }
  if (!cfg || !st) return <div className="flex justify-center py-20"><Spinner className="size-7" /></div>

  const b = (p: string) => ({ checked: !!get(cfg, p), onChange: (v: boolean) => setCfg(set(cfg, p, v)) })
  const t = (p: string) => ({ value: get(cfg, p) ?? '', onChange: (e: any) => setCfg(set(cfg, p, e.target.value)) })
  const n = (p: string) => ({ value: get(cfg, p) ?? '', inputMode: 'decimal' as const, onChange: (e: any) => setCfg(set(cfg, p, e.target.value === '' ? 0 : Number(e.target.value.replace(/[^\d.]/g, '')))) })

  const proxies: { name: string; url: string }[] = cfg.proxies || []
  const httpProxies = proxies.filter((p) => /^(https?|ftp):\/\//i.test(p.url.trim()))
  /** proxy dropdown options; `inherit` is the label of the empty value */
  const proxyOpts = (inherit: string | null, onlyHttp = false) => [
    ...(inherit !== null ? [{ value: '', label: inherit }] : []),
    { value: 'direct', label: '直连（不走代理）' },
    ...(onlyHttp ? httpProxies : proxies).filter((p) => p.name).map((p) => ({ value: p.name, label: `${p.name}  ·  ${p.url}` })),
  ]
  const nameOf = (spec: string) => !spec ? '不使用代理' : spec === 'direct' ? '直连' : spec
  const engineName = (e: any) => e.name || e.kind
  const sources = [...(cfg.search.engines || []).filter((e: any) => e.enabled).map(engineName), ...(cfg.search.builtin || []), ...(cfg.search.torznab || []).filter((t: any) => t.enabled).map((t: any) => t.name || 'torznab')]

  const sections: Record<string, ReactNode> = {
    download: <>
      <Group title="下载引擎" extra={<Ok ok={st.aria2.running} text={st.aria2.running ? 'aria2 ' + (st.aria2.version || '') : '未运行'} />}>
        <div className="space-y-1 text-sm text-muted">
          <div>{st.active_tasks} 个活动任务{st.aria2.binary && <> · <span className="font-mono text-xs">{st.aria2.binary}</span></>}</div>
          {st.aria2.error && <div className="break-all text-xs text-danger">{st.aria2.error}</div>}
        </div>
        <Disk d={st.incoming} label="下载目录" />
      </Group>
      <Group title="并发与分片">
        <Grid>
          <Field label="同时下载任务数"><Input {...n('aria2.max_concurrent')} /></Field>
          <Field label="单任务分片数" hint="HTTP/FTP 多连接分段下载，1-64"><Input {...n('aria2.split')} /></Field>
          <Field label="单服务器最大连接数" hint="1-16"><Input {...n('aria2.max_connection_per_server')} /></Field>
          <Field label="最小分片大小"><Input {...t('aria2.min_split_size')} placeholder="1M" /></Field>
        </Grid>
      </Group>
      <Group title="限速">
        <Grid>
          <Field label="全局下载限速" hint="0 为不限，如 10M"><Input {...t('aria2.max_download_limit')} /></Field>
          <Field label="全局上传限速"><Input {...t('aria2.max_upload_limit')} /></Field>
        </Grid>
      </Group>
      <Group title="BitTorrent">
        <Grid>
          <Field label="分享率" hint="达到后停止做种，0 = 完成即停"><Input {...n('aria2.seed_ratio')} /></Field>
          <Field label="监听端口" hint="在路由器上转发此端口可提升速度"><Input {...n('aria2.bt_listen_port')} /></Field>
        </Grid>
        <Field label="Tracker 列表" hint="每行一个" className="mt-4">
          <Textarea rows={4} className="font-mono text-xs" value={(cfg.aria2.bt_trackers || []).join('\n')} onChange={(e) => setCfg(set(cfg, 'aria2.bt_trackers', e.target.value.split('\n')))} onBlur={(e) => setCfg(set(cfg, 'aria2.bt_trackers', e.target.value.split(/[\n,]/).map((s) => s.trim()).filter(Boolean)))} />
        </Field>
      </Group>
      <ProxyList cfg={cfg} setCfg={setCfg} />
      <Group title="下载代理" desc="aria2 只支持 HTTP 代理（http://），SOCKS 代理不能用于下载">
        <Grid>
          <Field label="默认代理" hint="未匹配任何规则的下载使用"><Select {...t('aria2.all_proxy')} options={proxyOpts('不使用代理', true).filter((o) => o.value !== 'direct')} /></Field>
          <Field label="磁盘最少剩余空间 (MB)"><Input {...n('library.min_free_space_mb')} /></Field>
        </Grid>
        <div className="mt-4 text-[13px] font-medium">分流规则 <span className="font-normal text-muted">· 从上到下第一条匹配生效；新建下载时还可单独指定</span></div>
        <div className="mt-2 space-y-2">
          {(cfg.aria2.proxy_rules || []).map((r: any, i: number) => (
            <div key={i} className="flex items-center gap-2">
              <Input className="flex-1 font-mono text-xs" placeholder="github.com, *.example.org, bt, *" value={r.pattern} onChange={(e) => setCfg(set(cfg, `aria2.proxy_rules.${i}.pattern`, e.target.value))} />
              <Select className="w-52" value={r.proxy} onChange={(e) => setCfg(set(cfg, `aria2.proxy_rules.${i}.proxy`, e.target.value))} options={proxyOpts(null, true)} />
              <IconButton label="删除" icon={<Trash2 className="size-4" />} className="hover:text-danger" onClick={() => setCfg(set(cfg, 'aria2.proxy_rules', cfg.aria2.proxy_rules.filter((_: any, j: number) => j !== i)))} />
            </div>
          ))}
          <Button size="sm" icon={<Plus className="size-4" />} onClick={() => setCfg(set(cfg, 'aria2.proxy_rules', [...(cfg.aria2.proxy_rules || []), { pattern: '', proxy: 'direct' }]))}>添加规则</Button>
          <p className="text-xs text-muted">匹配写法：域名（含子域名）、<code>bt</code> 表示磁力与种子任务、<code>*</code> 表示全部；多个用逗号分隔。BT 的 DHT / UDP 流量无法走 HTTP 代理。</p>
        </div>
      </Group>
    </>,
    search: <>
      <Group title="内置来源" extra={<span className="text-sm text-muted">当前生效 {st.search.providers.length} 个来源</span>}>
        {st.search.providers.length > 0 && <div className="mb-4 flex flex-wrap items-center gap-1.5 text-sm"><span className="text-muted">生效中：</span>{st.search.providers.map((p: string) => <Badge key={p} tone="success">{p}</Badge>)}</div>}
        <div className="flex flex-wrap gap-2">
          {['nyaa', 'yts', 'apibay', '1337x'].map((p) => {
            const on = (cfg.search.builtin || []).includes(p)
            return <button key={p} onClick={() => setCfg(set(cfg, 'search.builtin', on ? cfg.search.builtin.filter((x: string) => x !== p) : [...cfg.search.builtin, p]))}
              className={cn('h-9 rounded-lg border px-4 text-sm font-medium transition', on ? 'border-primary bg-primary-soft text-primary' : 'border-line text-muted hover:text-fg')}>{p}</button>
          })}
        </div>
        <Grid className="mt-4">
          <Field label="单来源超时 (毫秒)"><Input {...n('search.timeout_ms')} /></Field>
        </Grid>
      </Group>
      <ProxyList cfg={cfg} setCfg={setCfg} />
      <Group title="搜索代理" desc="每个来源可单独选择走哪个代理或直连；搜索支持 HTTP 与 SOCKS 代理">
        <Field label="默认代理" hint="同时用于 AI 与 RSS 请求；来源选「跟随默认」时使用" className="max-w-md">
          <Select {...t('search.proxy')} options={proxyOpts('不使用代理').filter((o) => o.value !== 'direct')} />
        </Field>
        <ul className="mt-4 divide-y divide-line rounded-xl border border-line">
          {sources.map((s: string) => {
            const v = cfg.search.source_proxy?.[s] ?? ''
            return (
              <li key={s} className="flex items-center gap-3 px-3 py-2">
                <span className="min-w-0 flex-1 truncate text-sm" title={catalog.find((c) => c.name === s)?.note}>{catalog.find((c) => c.name === s)?.label || s}</span>
                <Select className="w-56" value={v} options={proxyOpts(`跟随默认（${nameOf(cfg.search.proxy)}）`)} onChange={(e) => {
                  const m = { ...(cfg.search.source_proxy || {}) }
                  if (e.target.value) m[s] = e.target.value; else delete m[s]
                  setCfg(set(cfg, 'search.source_proxy', m))
                }} />
              </li>
            )
          })}
          {sources.length === 0 && <li className="px-3 py-4 text-center text-sm text-muted">没有启用的来源</li>}
        </ul>
      </Group>
      <Group title="网页搜索引擎" desc="用 Brave、DuckDuckGo、Bing、Google 等搜索含磁力 / 种子的网页，再打开前几个结果页提取下载链接。结果较杂，适合内置来源搜不到时补充">
        <div className="space-y-3">
          {(cfg.search.engines || []).map((e: any, i: number) => {
            const p = (k: string) => `search.engines.${i}.${k}`
            return (
              <div key={i} className="rounded-xl border border-line p-3">
                <div className="mb-3 flex items-center gap-3">
                  <Select className="w-56" value={e.kind} onChange={(ev) => setCfg(set(cfg, p('kind'), ev.target.value))} options={engineKinds.map((k) => ({ value: k.kind, label: k.label }))} />
                  <Input className="flex-1" placeholder={`来源名称（默认 ${e.kind}）`} value={e.name} onChange={(ev) => setCfg(set(cfg, p('name'), ev.target.value.trim()))} />
                  <Switch checked={e.enabled} onChange={(v) => setCfg(set(cfg, p('enabled'), v))} />
                  <IconButton label="删除" icon={<Trash2 className="size-4" />} className="hover:text-danger" onClick={() => setCfg(set(cfg, 'search.engines', cfg.search.engines.filter((_: any, j: number) => j !== i)))} />
                </div>
                <div className="grid gap-3 sm:grid-cols-2">
                  <Field label="附加关键词" hint="追加在搜索词后，引导到下载页"><Input value={e.suffix} onChange={(ev) => setCfg(set(cfg, p('suffix'), ev.target.value))} placeholder="magnet torrent" /></Field>
                  <Field label="每次打开结果页数" hint="越多越全，也越慢（1-20）"><Input inputMode="numeric" value={e.max_pages} onChange={(ev) => setCfg(set(cfg, p('max_pages'), Number(ev.target.value.replace(/\D/g, '')) || 0))} /></Field>
                  {e.kind === 'google' && <>
                    <Field label="API Key" hint="Google Cloud 控制台启用 Custom Search API 后获取"><Input type="password" value={e.api_key} onChange={(ev) => setCfg(set(cfg, p('api_key'), ev.target.value))} /></Field>
                    <Field label="搜索引擎 ID (cx)" hint="在 Programmable Search Engine 创建，选择搜索整个网络"><Input value={e.cx} onChange={(ev) => setCfg(set(cfg, p('cx'), ev.target.value))} /></Field>
                  </>}
                  {e.kind === 'searxng' && <Field label="实例地址" className="sm:col-span-2" hint="需开启 JSON 输出（settings.yml: search.formats 加入 json）"><Input className="font-mono text-xs" placeholder="http://127.0.0.1:8888" value={e.url} onChange={(ev) => setCfg(set(cfg, p('url'), ev.target.value))} /></Field>}
                </div>
              </div>
            )
          })}
          <Button icon={<Plus className="size-4" />} onClick={() => setCfg(set(cfg, 'search.engines', [...(cfg.search.engines || []), { name: '', kind: 'brave', enabled: true, suffix: 'magnet torrent', max_pages: 8, api_key: '', cx: '', url: '' }]))}>添加搜索引擎</Button>
          <p className="text-xs text-muted">Google 网页版要求执行 JavaScript，无法直接抓取，只能通过官方 Custom Search API（每天 100 次免费）或自建 SearXNG 接入。</p>
        </div>
      </Group>
      <Group title="Torznab 索引器" desc="通过 Jackett / Prowlarr 聚合数百个站点">
        <div className="space-y-3">
          {(cfg.search.torznab || []).map((ix: any, i: number) => (
            <div key={i} className="rounded-xl border border-line p-3">
              <div className="mb-3 flex items-center gap-3">
                <Input className="flex-1" placeholder="名称" value={ix.name} onChange={(e) => setCfg(set(cfg, `search.torznab.${i}.name`, e.target.value))} />
                <Switch checked={ix.enabled} onChange={(v) => setCfg(set(cfg, `search.torznab.${i}.enabled`, v))} />
                <IconButton label="删除" icon={<Trash2 className="size-4" />} className="hover:text-danger" onClick={() => setCfg(set(cfg, 'search.torznab', cfg.search.torznab.filter((_: any, j: number) => j !== i)))} />
              </div>
              <div className="grid gap-3 sm:grid-cols-[2fr_1fr]">
                <Input placeholder="http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api" value={ix.url} onChange={(e) => setCfg(set(cfg, `search.torznab.${i}.url`, e.target.value))} className="font-mono text-xs" />
                <Input type="password" placeholder="API Key" value={ix.api_key} onChange={(e) => setCfg(set(cfg, `search.torznab.${i}.api_key`, e.target.value))} />
              </div>
            </div>
          ))}
          <Button icon={<Plus className="size-4" />} onClick={() => setCfg(set(cfg, 'search.torznab', [...(cfg.search.torznab || []), { name: '', url: '', api_key: '', enabled: true }]))}>添加索引器</Button>
        </div>
      </Group>
    </>,
    organize: <>
      <Group title="自动整理">
        <Switch {...b('organize.auto')} label="下载完成后自动整理" hint="移动到媒体库并按 分类/标题 (年份)/ 归档" />
        <Field label="整理方式" className="mt-3 max-w-xs" hint="硬链接不占额外空间、可继续做种（需在同一磁盘）">
          <Select {...t('organize.move_mode')} options={[{ value: 'move', label: '移动' }, { value: 'hardlink', label: '硬链接' }, { value: 'copy', label: '复制' }]} />
        </Field>
      </Group>
      <Group title="AI 分类" extra={st.ai.enabled ? <Badge tone="primary">运行中 · {st.ai.model}</Badge> : <span className="text-sm text-muted">未启用（使用规则分类）</span>} desc="OpenAI 兼容接口：DeepSeek、OpenAI、通义、本地 Ollama 等">
        <Switch {...b('ai.enabled')} label="启用 AI 分类" hint="规则不确定时请 AI 判断类型与规范标题" />
        {cfg.ai.enabled && <>
          <div className="mt-2 mb-3 flex flex-wrap gap-2">
            {[['DeepSeek', 'https://api.deepseek.com/v1', 'deepseek-chat'], ['OpenAI', 'https://api.openai.com/v1', 'gpt-4o-mini'], ['Ollama', 'http://127.0.0.1:11434/v1', 'qwen2.5:7b']].map(([l, u, m]) => (
              <button key={l} onClick={() => setCfg(set(set(cfg, 'ai.base_url', u), 'ai.model', m))} className={cn('h-8 rounded-full border px-3 text-xs font-medium', cfg.ai.base_url === u ? 'border-primary bg-primary-soft text-primary' : 'border-line text-muted')}>{l}</button>
            ))}
          </div>
          <Grid>
            <Field label="API 地址"><Input {...t('ai.base_url')} className="font-mono text-xs" /></Field>
            <Field label="模型"><Input {...t('ai.model')} /></Field>
            <Field label="API Key"><Input type="password" {...t('ai.api_key')} /></Field>
            <Field label="置信度阈值" hint="规则置信度低于此值时调用 AI（0-1）"><Input {...n('ai.threshold')} /></Field>
          </Grid>
          <div className="mt-2"><Switch {...b('ai.always')} label="总是使用 AI" hint="每个资源都请 AI 判断，更准确但更慢、消耗更多额度" /></div>
        </>}
      </Group>
      <Group title="分类目录名">
        <Grid>{Object.keys(cfg.organize.category_dirs).map((k) => <Field key={k} label={k}><Input {...t(`organize.category_dirs.${k}`)} /></Field>)}</Grid>
      </Group>
    </>,
    share: <>
      <Group title="协议">
        <div className="divide-y divide-line">
          <Switch {...b('share.webdav')} label="WebDAV" hint="可被 Finder、Windows、Infuse、Kodi 挂载，用 ResHub 账号登录" />
          {st.shares.webdav && <StatusLine><Ok ok text="已开启" /><Copyable text={location.origin + st.shares.webdav} /></StatusLine>}
          <Switch {...b('share.rss_feed')} label="RSS 输出" hint="把新入库的资源作为 RSS 订阅源，在「RSS」页面获取带令牌的订阅地址" />
          <Switch {...b('share.ftp.enabled')} label="FTP 服务" hint="修改后需重启服务" />
          {st.shares.ftp && <StatusLine><Ok ok text="运行中" /><Copyable text={`ftp://${location.hostname}:${st.shares.ftp.split(':').pop()}`} /></StatusLine>}
          {cfg.share.ftp.enabled && <Grid className="py-3"><Field label="FTP 监听地址"><Input {...t('share.ftp.listen')} /></Field><Field label="被动端口范围"><Input {...t('share.ftp.passive_ports')} /></Field></Grid>}
          <Switch {...b('share.smb.enabled')} label="SMB 共享" hint="Linux 使用 Samba，macOS / Windows 使用系统文件共享；修改后需重启" />
          {st.shares.smb.enabled && <StatusLine><Ok ok={st.shares.smb.running} text={st.shares.smb.backend} />{st.shares.smb.url && <Copyable text={st.shares.smb.url.replace('<host>', location.hostname)} />}{st.shares.smb.message && <span className="w-full text-xs text-muted">{st.shares.smb.message}</span>}</StatusLine>}
          {cfg.share.smb.enabled && <div className="py-3"><Grid><Field label="共享名"><Input {...t('share.smb.share_name')} /></Field></Grid><Switch {...b('share.smb.guest')} label="允许访客只读访问" /></div>}
        </div>
      </Group>
      <Group title="播放与转码" extra={<div className="flex flex-wrap items-center justify-end gap-1.5">
        <Ok ok={!!st.ffmpeg.path} text={st.ffmpeg.path ? 'ffmpeg' : '未安装 ffmpeg'} />
        {st.ffmpeg.transcode && <Badge tone="success">实时转码可用</Badge>}
        {st.ffmpeg.hw_encoder && <Badge tone="primary"><Cpu className="size-3" />{st.ffmpeg.hw_encoder}</Badge>}
      </div>}>
        <div className="divide-y divide-line">
          <Switch {...b('transcode.enabled')} label="实时转码" hint="浏览器不支持的格式（MKV/HEVC/DTS…）转为 HLS 播放，需要 ffmpeg" />
          <Switch {...b('transcode.thumbnails')} label="生成缩略图" />
        </div>
        <Grid className="mt-3">
          <Field label="硬件加速"><Select {...t('transcode.hw_accel')} options={['auto', 'none', 'videotoolbox', 'nvenc', 'qsv', 'vaapi'].map((v) => ({ value: v, label: v === 'auto' ? '自动检测' : v === 'none' ? '关闭' : v }))} /></Field>
          <Field label="最大同时转码数"><Input {...n('transcode.max_jobs')} /></Field>
        </Grid>
      </Group>
      <Group title="RSS 订阅"><Grid><Field label="检查间隔（分钟）"><Input {...n('rss.interval_min')} /></Field></Grid></Group>
    </>,
    system: <>
      <Group title="运行状态">
        <dl className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
          <Kv k="版本">ResHub {st.version}</Kv>
          <Kv k="平台">{st.os}/{st.arch}</Kv>
          <Kv k="已运行">{fmtUptime(st.uptime)}</Kv>
          <Kv k="媒体库">{st.library.files} 个文件 · {fmtBytes(st.library.bytes)}</Kv>
        </dl>
        <Disk d={st.library.disk} label="媒体库磁盘" />
        <Disk d={st.incoming} label="下载目录磁盘" />
      </Group>
      <Group title="运行模式">
        <Field label="性能配置" hint="低内存模式适合 512MB 内存的 ARM 设备：减少并发并关闭实时转码" className="max-w-xs">
          <Select {...t('profile')} options={[{ value: '', label: '默认' }, { value: 'lowmem', label: '低内存' }]} />
        </Field>
      </Group>
      <Group title="服务与路径" desc="以下修改需要重启服务生效">
        <Grid>
          <Field label="监听地址"><Input {...t('server.listen')} /></Field>
          <Field label="外部访问地址" hint="用于 RSS 链接，如 http://nas.local:8080"><Input {...t('server.public_url')} /></Field>
          <Field label="媒体库目录"><Input {...t('library.root')} className="font-mono text-xs" /></Field>
          <Field label="下载目录"><Input {...t('library.incoming')} className="font-mono text-xs" /></Field>
        </Grid>
        <div className="mt-3"><Switch {...b('library.watch')} label="监听媒体库外部变化" hint="外部拷入的文件自动入库" /></div>
      </Group>
    </>,
    users: <Users />,
  }

  return (
    <div className="pb-20">
      <PageHeader title="设置与状态" sub={<span className="inline-flex flex-wrap items-center gap-x-3 gap-y-1">
        <span>ResHub {st.version} · 已运行 {fmtUptime(st.uptime)}</span>
        <Ok ok={st.aria2.running} text={st.aria2.running ? '下载引擎正常' : '下载引擎未运行'} />
      </span>} />
      <div className="flex flex-col gap-4 md:flex-row md:gap-8">
        <nav className="no-scrollbar -mx-3 flex shrink-0 gap-1 overflow-x-auto px-3 md:mx-0 md:w-44 md:flex-col md:px-0">
          {TABS.map((x) => (
            <button key={x.key} onClick={() => go('settings', x.key)}
              className={cn('flex h-9 shrink-0 items-center gap-2.5 rounded-lg px-3 text-sm font-medium transition [&_svg]:size-4', tab === x.key ? 'bg-primary-soft text-primary' : 'text-muted hover:bg-surface-2 hover:text-fg')}>
              {x.icon}{x.label}
            </button>
          ))}
        </nav>
        <div className="min-w-0 max-w-3xl flex-1 space-y-4">{sections[tab]}</div>
      </div>
      {dirty && tab !== 'users' && (
        <div className="fixed inset-x-3 bottom-[calc(1rem+env(safe-area-inset-bottom))] z-40 mx-auto flex max-w-md items-center gap-2 rounded-2xl border border-line bg-surface p-2 pl-4 shadow-2xl md:bottom-6">
          <span className="flex-1 text-sm">有未保存的更改</span>
          <Button size="sm" variant="ghost" onClick={() => setCfg(orig)}>还原</Button>
          <Button size="sm" variant="primary" loading={saving} onClick={save}>保存</Button>
        </div>
      )}
    </div>
  )
}

/** Named proxies shared by search sources and download rules. */
function ProxyList({ cfg, setCfg }: { cfg: Cfg; setCfg: (c: Cfg) => void }) {
  const list: { name: string; url: string }[] = cfg.proxies || []
  return (
    <Group title="代理列表" desc="在这里登记代理，搜索来源与下载规则按名称引用；改名后需重新选择引用它的地方">
      <div className="space-y-2">
        {list.map((p, i) => (
          <div key={i} className="flex items-center gap-2">
            <Input className="w-36" placeholder="名称，如 clash" value={p.name} onChange={(e) => setCfg(set(cfg, `proxies.${i}.name`, e.target.value.trim()))} />
            <Input className="flex-1 font-mono text-xs" placeholder="http://127.0.0.1:7890 或 socks5h://127.0.0.1:1080" value={p.url} onChange={(e) => setCfg(set(cfg, `proxies.${i}.url`, e.target.value))} />
            {p.url && <Badge tone={/^(https?|ftp):\/\//i.test(p.url.trim()) ? 'success' : undefined}>{/^(https?|ftp):\/\//i.test(p.url.trim()) ? '搜索+下载' : '仅搜索'}</Badge>}
            <IconButton label="删除" icon={<Trash2 className="size-4" />} className="hover:text-danger" onClick={() => setCfg(set(cfg, 'proxies', list.filter((_, j) => j !== i)))} />
          </div>
        ))}
        <Button size="sm" icon={<Plus className="size-4" />} onClick={() => setCfg(set(cfg, 'proxies', [...list, { name: list.length ? `proxy${list.length + 1}` : 'proxy', url: '' }]))}>添加代理</Button>
      </div>
    </Group>
  )
}

function Group({ title, desc, extra, children }: { title: ReactNode; desc?: ReactNode; extra?: ReactNode; children: ReactNode }) {
  return (
    <Card className="p-4 sm:p-5">
      <div className="flex flex-wrap items-center justify-between gap-2"><h3 className="font-semibold">{title}</h3>{extra}</div>
      {desc && <p className="mt-0.5 text-sm text-muted">{desc}</p>}
      <div className="mt-4">{children}</div>
    </Card>
  )
}
function Ok({ ok, text }: { ok: boolean; text?: string }) {
  return <span className={cn('inline-flex items-center gap-1 text-sm font-medium', ok ? 'text-success' : 'text-danger')}>{ok ? <CircleCheck className="size-4" /> : <CircleX className="size-4" />}{text || (ok ? '正常' : '不可用')}</span>
}
function StatusLine({ children }: { children: ReactNode }) {
  return <div className="-mt-1 mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-surface-2/60 px-3 py-2">{children}</div>
}
function Copyable({ text }: { text: string }) {
  return (
    <span className="flex min-w-0 items-center gap-1">
      <span className="min-w-0 truncate font-mono text-xs">{text}</span>
      <IconButton size="icon-sm" label="复制" icon={<Copy className="size-3.5" />} onClick={async () => { if (await copyText(text)) toast.success('已复制') }} />
    </span>
  )
}
function Kv({ k, children }: { k: string; children: ReactNode }) {
  return <div className="flex gap-3"><dt className="w-16 shrink-0 text-muted">{k}</dt><dd className="min-w-0">{children}</dd></div>
}
function Disk({ d, label }: { d: any; label: string }) {
  if (!d?.total) return null
  const used = d.total - d.free, pct = (used * 100) / d.total
  return (
    <div className="mt-4">
      <div className="mb-1.5 flex items-center justify-between text-sm"><span className="font-medium">{label}</span><span className="tabular-nums text-muted">{fmtBytes(d.free)} 可用 / 共 {fmtBytes(d.total)}</span></div>
      <Progress value={pct} tone={pct > 90 ? 'danger' : pct > 75 ? 'warning' : 'primary'} className="h-2" />
      <div className="mt-1 truncate font-mono text-xs text-muted" title={d.path}>{d.path}</div>
    </div>
  )
}
function fmtUptime(sec: number) {
  const d = Math.floor(sec / 86400), h = Math.floor((sec % 86400) / 3600), m = Math.floor((sec % 3600) / 60)
  return (d ? d + ' 天 ' : '') + (h ? h + ' 小时 ' : '') + m + ' 分钟'
}
function Grid({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('grid gap-4 sm:grid-cols-2', className)}>{children}</div>
}

function Users() {
  const [rows, setRows] = useState<any[]>([])
  const [edit, setEdit] = useState<{ name: string; password: string; role: string; isNew: boolean } | null>(null)
  const [pw, setPw] = useState<{ old: string; new: string } | null>(null)
  const dialogs = useDialogs()
  const load = () => api('/users').then(setRows)
  useEffect(() => { load() }, [])
  const saveUser = async () => {
    try { await api('/users', { body: edit }); setEdit(null); load(); toast.success('已保存') } catch (e: any) { toast.error(e.message) }
  }
  return (
    <>
      <Group title="用户" desc="账号同样用于 WebDAV / FTP 登录；只读用户可浏览、播放，但不能下载、删除或修改">
        <ul className="divide-y divide-line rounded-xl border border-line">
          {rows.map((u) => (
            <li key={u.name} className="flex items-center gap-3 px-3 py-2.5">
              <span className="flex size-8 items-center justify-center rounded-full bg-primary-soft text-sm font-semibold text-primary">{u.name[0]?.toUpperCase()}</span>
              <span className="flex-1 font-medium">{u.name}</span>
              {u.role === 'admin' ? <Badge tone="primary"><Shield className="size-3" />管理员</Badge> : <Badge>只读</Badge>}
              <Button size="sm" variant="ghost" onClick={() => setEdit({ name: u.name, password: '', role: u.role, isNew: false })}>重置密码</Button>
              <IconButton label="删除" icon={<Trash2 className="size-4" />} className="hover:text-danger" onClick={async () => {
                if (!(await dialogs.confirm({ title: `删除用户 ${u.name}？`, okText: '删除', danger: true }))) return
                try { await api(`/users/${encodeURIComponent(u.name)}`, { method: 'DELETE' }); load() } catch (e: any) { toast.error(e.message) }
              }} />
            </li>
          ))}
        </ul>
        <div className="mt-3 flex gap-2">
          <Button icon={<Plus className="size-4" />} onClick={() => setEdit({ name: '', password: '', role: 'viewer', isNew: true })}>添加用户</Button>
          <Button icon={<Wand2 className="size-4" />} onClick={() => setPw({ old: '', new: '' })}>修改我的密码</Button>
        </div>
      </Group>
      <Modal open={!!edit} onClose={() => setEdit(null)} title={edit?.isNew ? '添加用户' : '重置密码'} size="sm"
        footer={<><Button onClick={() => setEdit(null)}>取消</Button><Button variant="primary" disabled={!edit?.name || (edit?.password.length || 0) < 6} onClick={saveUser}>保存</Button></>}>
        {edit && <div className="space-y-4">
          <Field label="用户名"><Input value={edit.name} disabled={!edit.isNew} onChange={(e) => setEdit({ ...edit, name: e.target.value })} autoCapitalize="off" /></Field>
          <Field label="密码" hint="至少 6 位"><Input type="password" value={edit.password} onChange={(e) => setEdit({ ...edit, password: e.target.value })} autoComplete="new-password" /></Field>
          <Field label="角色"><Select value={edit.role} onChange={(e) => setEdit({ ...edit, role: e.target.value })} options={[{ value: 'viewer', label: '只读' }, { value: 'admin', label: '管理员' }]} /></Field>
        </div>}
      </Modal>
      <Modal open={!!pw} onClose={() => setPw(null)} title="修改密码" size="sm"
        footer={<><Button onClick={() => setPw(null)}>取消</Button><Button variant="primary" disabled={!pw?.old || (pw?.new.length || 0) < 6} onClick={async () => { try { await api('/auth/password', { body: pw }); toast.success('密码已修改'); setPw(null) } catch (e: any) { toast.error(e.status === 403 ? '当前密码不正确' : e.message) } }}>保存</Button></>}>
        {pw && <div className="space-y-4">
          <Field label="当前密码"><Input type="password" value={pw.old} onChange={(e) => setPw({ ...pw, old: e.target.value })} autoComplete="current-password" /></Field>
          <Field label="新密码" hint="至少 6 位"><Input type="password" value={pw.new} onChange={(e) => setPw({ ...pw, new: e.target.value })} autoComplete="new-password" /></Field>
        </div>}
      </Modal>
    </>
  )
}