import { useEffect, useRef, useState } from 'react'
import { Modal, Spin, Alert, Space, Button, Tag, Typography, Image } from 'antd'
import { DownloadOutlined, LeftOutlined, RightOutlined } from '@ant-design/icons'
import Hls from 'hls.js'
import { api, choosePlayback, fmtBytes, fmtDuration, withToken } from '../api'

export type PreviewTarget = { id: number; name: string; kind: string }

/** Unified previewer: video/audio player (direct or HLS), image viewer with prev/next, text/pdf. */
export default function Preview({ target, list, onClose, onNavigate }: { target: PreviewTarget | null; list?: PreviewTarget[]; onClose: () => void; onNavigate?: (t: PreviewTarget) => void }) {
  const [info, setInfo] = useState<any>(null)
  const [err, setErr] = useState('')
  const [mode, setMode] = useState<'direct' | 'hls' | 'none'>('none')
  const videoRef = useRef<HTMLVideoElement | null>(null)
  const hlsRef = useRef<Hls | null>(null)

  useEffect(() => {
    setInfo(null); setErr('')
    if (!target) return
    api(`/library/${target.id}/play`).then(setInfo).catch((e) => setErr(e.message))
  }, [target?.id])

  // attach the media source
  useEffect(() => {
    const v = videoRef.current
    hlsRef.current?.destroy(); hlsRef.current = null
    if (!info || !v || !['video', 'audio'].includes(info.item.kind)) return
    const choice = choosePlayback(info, (m) => !!v.canPlayType(m))
    setMode(choice.mode)
    start(choice.mode, choice.url)
    return () => { hlsRef.current?.destroy(); hlsRef.current = null }
  }, [info])

  const start = (m: 'direct' | 'hls' | 'none', url: string) => {
    const v = videoRef.current
    if (!v) return
    hlsRef.current?.destroy(); hlsRef.current = null
    if (m === 'hls') {
      if (Hls.isSupported()) {
        const h = new Hls({ maxBufferLength: 30, startPosition: 0 })
        h.loadSource(url); h.attachMedia(v)
        h.on(Hls.Events.ERROR, (_, d) => { if (d.fatal) setErr('转码播放失败：' + d.details) })
        hlsRef.current = h
      } else v.src = url // Safari native HLS
    } else {
      v.src = url
    }
    v.play().catch(() => {})
  }

  const onVideoError = () => {
    // direct playback failed -> fall back to transcoding when possible
    if (mode === 'direct' && info?.hls) { setMode('hls'); start('hls', info.hls) }
    else if (mode === 'direct') setErr('浏览器无法播放此格式，且服务器未启用转码（需要 ffmpeg）')
  }

  const idx = list && target ? list.findIndex(x => x.id === target.id) : -1
  const nav = (d: number) => { if (list && idx >= 0 && onNavigate) { const n = list[(idx + d + list.length) % list.length]; if (n) onNavigate(n) } }
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (!target || target.kind === 'video') return; if (e.key === 'ArrowRight') nav(1); if (e.key === 'ArrowLeft') nav(-1) }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  })

  const it = info?.item
  const isMedia = target && ['video', 'audio'].includes(target.kind)
  return (
    <Modal open={!!target} onCancel={() => { videoRef.current?.pause(); onClose() }} footer={null} width={target?.kind === 'audio' ? 560 : '90vw'} style={{ top: 20, maxWidth: 1400 }} title={target?.name} destroyOnHidden>
      {err && <Alert type="error" message={err} showIcon style={{ marginBottom: 8 }} />}
      {!info && !err && <Spin style={{ display: 'block', margin: 40 }} />}
      {info && isMedia && (
        <div>
          {target!.kind === 'video'
            ? <video ref={videoRef} controls autoPlay playsInline style={{ width: '100%', maxHeight: '75vh' }} onError={onVideoError} crossOrigin="anonymous">
                {info.subtitles.map((s: any, i: number) => <track key={s.id} kind="subtitles" src={s.url} label={s.name} default={i === 0} />)}
              </video>
            : <audio ref={videoRef as any} controls autoPlay style={{ width: '100%' }} onError={onVideoError} onEnded={() => nav(1)} />}
        </div>
      )}
      {info && target?.kind === 'image' && (
        <div style={{ textAlign: 'center' }}>
          <Image src={info.direct} style={{ maxHeight: '75vh', maxWidth: '100%', objectFit: 'contain' }} preview={false} />
        </div>
      )}
      {info && target && ['document', 'book', 'other', 'subtitle'].includes(target.kind) && (
        ['pdf', 'txt', 'md', 'srt', 'vtt', 'ass', 'nfo', 'log', 'json', 'csv'].includes(it.ext)
          ? <iframe src={info.direct} style={{ width: '100%', height: '75vh', border: 0, background: '#fff' }} />
          : <Alert type="info" message="此文件类型不支持在线预览，请下载后查看" />
      )}
      {it && (
        <Space wrap style={{ marginTop: 12 }}>
          {list && list.length > 1 && <><Button icon={<LeftOutlined />} onClick={() => nav(-1)} /><Button icon={<RightOutlined />} onClick={() => nav(1)} /></>}
          <Button icon={<DownloadOutlined />} href={info.download}>下载</Button>
          <Tag>{fmtBytes(it.size)}</Tag>
          {it.duration && <Tag>{fmtDuration(it.duration)}</Tag>}
          {it.width && <Tag>{it.width}×{it.height}</Tag>}
          {it.vcodec && <Tag>{it.vcodec}</Tag>}
          {it.acodec && <Tag>{it.acodec}</Tag>}
          {isMedia && <Tag color={mode === 'hls' ? 'orange' : 'green'}>{mode === 'hls' ? '实时转码' : '直接播放'}</Tag>}
          {isMedia && info.hls && mode === 'direct' && <Button size="small" onClick={() => { setMode('hls'); start('hls', info.hls) }}>卡顿/无画面？切换转码</Button>}
          <Typography.Text type="secondary" className="mono">{it.rel_path}</Typography.Text>
        </Space>
      )}
    </Modal>
  )
}

export function thumbUrl(id: number) { return withToken(`/api/library/${id}/thumb`) }
