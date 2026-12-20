import { useEffect, useRef, useState } from 'react'
import { ChevronLeft, ChevronRight, Download, Info, Repeat, X } from 'lucide-react'
import type Hls from 'hls.js'
import { api, choosePlayback, fmtBytes, fmtDuration, withToken } from '../api'
import { Badge, cn, Spinner } from '../ui'

export type PreviewTarget = { id: number; name: string; kind: string }

/** Full-screen media viewer: video/audio (direct or HLS), images (swipe / arrow keys), documents. */
export default function Preview({ target, list, onClose, onNavigate }: { target: PreviewTarget | null; list?: PreviewTarget[]; onClose: () => void; onNavigate?: (t: PreviewTarget) => void }) {
  const [info, setInfo] = useState<any>(null)
  const [err, setErr] = useState('')
  const [mode, setMode] = useState<'direct' | 'hls' | 'none'>('none')
  const [showInfo, setShowInfo] = useState(false)
  const [chrome, setChrome] = useState(true)
  const videoRef = useRef<HTMLVideoElement | null>(null)
  const hlsRef = useRef<Hls | null>(null)
  const touch = useRef<{ x: number; y: number } | null>(null)
  const ref = useRef<HTMLDialogElement>(null)

  useEffect(() => {
    const d = ref.current
    if (!d) return
    if (target && !d.open) d.showModal()
    if (!target && d.open) d.close()
  }, [target])

  useEffect(() => {
    setInfo(null); setErr('')
    if (!target) return
    api(`/library/${target.id}/play`).then(setInfo).catch((e) => setErr(e.message))
  }, [target?.id])

  useEffect(() => {
    const v = videoRef.current
    hlsRef.current?.destroy(); hlsRef.current = null
    if (!info || !v || !['video', 'audio'].includes(info.item.kind)) return
    const c = choosePlayback(info, (m) => !!v.canPlayType(m))
    setMode(c.mode); start(c.mode, c.url)
    return () => { hlsRef.current?.destroy(); hlsRef.current = null }
  }, [info])

  const start = async (m: 'direct' | 'hls' | 'none', url: string) => {
    const v = videoRef.current
    if (!v) return
    hlsRef.current?.destroy(); hlsRef.current = null
    // Safari / iOS play HLS natively; elsewhere load hls.js on demand
    if (m === 'hls' && !v.canPlayType('application/vnd.apple.mpegurl')) {
      const { default: H } = await import('hls.js')
      if (H.isSupported()) {
        const h = new H({ maxBufferLength: 30 })
        h.loadSource(url); h.attachMedia(v)
        h.on(H.Events.ERROR, (_, d) => { if (d.fatal) setErr('转码播放失败：' + d.details) })
        hlsRef.current = h
        v.play().catch(() => {})
        return
      }
    }
    v.src = url
    v.play().catch(() => {})
  }
  const onMediaError = () => {
    if (mode === 'direct' && info?.hls) { setMode('hls'); start('hls', info.hls) }
    else if (mode === 'direct') setErr('浏览器无法播放此格式，服务器未启用转码（需要 ffmpeg）')
  }

  const idx = list && target ? list.findIndex((x) => x.id === target.id) : -1
  const canNav = !!list && list.length > 1 && !!onNavigate
  const nav = (d: number) => { if (canNav && idx >= 0) onNavigate!(list![(idx + d + list!.length) % list!.length]) }
  useEffect(() => {
    if (!target) return
    const k = (e: KeyboardEvent) => {
      if (target.kind === 'video' && document.activeElement === videoRef.current) return
      if (e.key === 'ArrowRight') nav(1)
      if (e.key === 'ArrowLeft') nav(-1)
    }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  })

  const close = () => { videoRef.current?.pause(); hlsRef.current?.destroy(); onClose() }
  const it = info?.item
  const isMedia = target && ['video', 'audio'].includes(target.kind)
  const textPreview = it && ['pdf', 'txt', 'md', 'srt', 'vtt', 'ass', 'nfo', 'log', 'json', 'csv'].includes(it.ext)

  return (
    <dialog ref={ref} onClose={close} onCancel={(e) => { e.preventDefault(); close() }} className="m-0 h-dvh max-h-none w-screen max-w-none bg-black p-0 text-white backdrop:bg-black">
      {target && (
        <div className="relative flex h-full flex-col"
          onTouchStart={(e) => { touch.current = { x: e.touches[0].clientX, y: e.touches[0].clientY } }}
          onTouchEnd={(e) => {
            const s = touch.current; touch.current = null
            if (!s || target.kind === 'video') return
            const dx = e.changedTouches[0].clientX - s.x, dy = e.changedTouches[0].clientY - s.y
            if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) nav(dx < 0 ? 1 : -1)
            else if (dy > 110 && Math.abs(dy) > Math.abs(dx) * 1.5) close()
          }}>
          {/* top bar */}
          <div className={cn('pt-safe absolute inset-x-0 top-0 z-20 bg-gradient-to-b from-black/80 to-transparent transition-opacity', !chrome && target.kind === 'image' && 'opacity-0')}>
            <div className="flex h-14 items-center gap-2 px-2 sm:px-4">
              <button onClick={close} className="flex size-10 items-center justify-center rounded-full hover:bg-white/10" aria-label="关闭"><X className="size-6" /></button>
              <div className="min-w-0 flex-1">
                <div className="truncate text-[15px] font-medium">{target.name}</div>
                {canNav && <div className="text-xs text-white/60">{idx + 1} / {list!.length}</div>}
              </div>
              {isMedia && it && (
                <span className={cn('hidden rounded-md px-2 py-0.5 text-xs sm:inline', mode === 'hls' ? 'bg-warning/25 text-warning' : 'bg-success/20 text-success')}>{mode === 'hls' ? '实时转码' : '原画直放'}</span>
              )}
              {isMedia && info?.hls && mode === 'direct' && (
                <button onClick={() => { setMode('hls'); start('hls', info.hls) }} className="flex h-9 items-center gap-1.5 rounded-full px-3 text-sm hover:bg-white/10" title="画面异常时切换为转码播放"><Repeat className="size-4" /><span className="hidden sm:inline">转码</span></button>
              )}
              <button onClick={() => setShowInfo(!showInfo)} className="flex size-10 items-center justify-center rounded-full hover:bg-white/10" aria-label="信息"><Info className="size-5" /></button>
              {info && <a href={info.download} className="flex size-10 items-center justify-center rounded-full hover:bg-white/10" aria-label="下载"><Download className="size-5" /></a>}
            </div>
          </div>

          {/* stage */}
          <div className="flex min-h-0 flex-1 items-center justify-center" onClick={() => target.kind === 'image' && setChrome(!chrome)}>
            {!info && !err && <Spinner className="size-8 text-white/70" />}
            {err && <div className="mx-6 max-w-md rounded-xl bg-white/10 p-4 text-center text-sm">{err}</div>}
            {info && target.kind === 'video' && (
              <video ref={videoRef} controls autoPlay playsInline onError={onMediaError} crossOrigin="anonymous" className="max-h-full w-full">
                {info.subtitles.map((s: any, i: number) => <track key={s.id} kind="subtitles" src={s.url} label={s.name} default={i === 0} />)}
              </video>
            )}
            {info && target.kind === 'audio' && (
              <div className="w-full max-w-md px-6 text-center">
                <img src={withToken(`/api/library/${target.id}/thumb`)} onError={(e) => ((e.target as HTMLImageElement).style.visibility = 'hidden')} className="mx-auto mb-8 aspect-square w-64 max-w-full rounded-2xl object-cover shadow-2xl" />
                <div className="mb-5 truncate text-lg font-medium">{target.name.replace(/\.[^.]+$/, '')}</div>
                <audio ref={videoRef as any} controls autoPlay onError={onMediaError} onEnded={() => nav(1)} className="w-full" />
              </div>
            )}
            {info && target.kind === 'image' && <img src={info.direct} alt={target.name} className="max-h-full max-w-full select-none object-contain" draggable={false} />}
            {info && !isMedia && target.kind !== 'image' && (
              textPreview ? <iframe src={info.direct} className="h-full w-full bg-white pt-14" /> : (
                <div className="text-center">
                  <div className="text-white/70">此类型不支持在线预览</div>
                  <a href={info.download} className="mt-4 inline-flex h-10 items-center gap-2 rounded-lg bg-white px-4 text-sm font-medium text-black"><Download className="size-4" />下载文件</a>
                </div>
              )
            )}
          </div>

          {canNav && target.kind !== 'video' && (
            <>
              <button onClick={() => nav(-1)} className="absolute left-3 top-1/2 z-10 hidden size-11 -translate-y-1/2 items-center justify-center rounded-full bg-white/10 backdrop-blur hover:bg-white/20 sm:flex" aria-label="上一个"><ChevronLeft className="size-6" /></button>
              <button onClick={() => nav(1)} className="absolute right-3 top-1/2 z-10 hidden size-11 -translate-y-1/2 items-center justify-center rounded-full bg-white/10 backdrop-blur hover:bg-white/20 sm:flex" aria-label="下一个"><ChevronRight className="size-6" /></button>
            </>
          )}

          {showInfo && it && (
            <div className="pb-safe absolute inset-x-0 bottom-0 z-20 bg-gradient-to-t from-black/90 via-black/70 to-transparent px-4 pb-4 pt-10 text-sm sm:px-6">
              <div className="flex flex-wrap gap-1.5">
                <Badge className="bg-white/15 text-white">{fmtBytes(it.size)}</Badge>
                {it.duration && <Badge className="bg-white/15 text-white">{fmtDuration(it.duration)}</Badge>}
                {it.width && <Badge className="bg-white/15 text-white">{it.width}×{it.height}</Badge>}
                {it.vcodec && <Badge className="bg-white/15 text-white">{it.vcodec}</Badge>}
                {it.acodec && <Badge className="bg-white/15 text-white">{it.acodec}</Badge>}
                {info.subtitles?.length > 0 && <Badge className="bg-white/15 text-white">{info.subtitles.length} 个字幕</Badge>}
              </div>
              <div className="mt-2 font-mono text-xs break-all text-white/60">{it.rel_path}</div>
            </div>
          )}
        </div>
      )}
    </dialog>
  )
}

export function thumbUrl(id: number) { return withToken(`/api/library/${id}/thumb`) }
