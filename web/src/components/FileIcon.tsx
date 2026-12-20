import { AppWindow, BookOpen, Captions, File, FileArchive, FileText, Film, Folder, Image, Magnet, Music } from 'lucide-react'
import { useState } from 'react'
import { cn } from '../ui'
import { thumbUrl } from './Preview'

const MAP: Record<string, { icon: typeof File; color: string }> = {
  dir: { icon: Folder, color: 'text-amber-500 bg-amber-500/12' },
  video: { icon: Film, color: 'text-indigo-500 bg-indigo-500/12' },
  audio: { icon: Music, color: 'text-fuchsia-500 bg-fuchsia-500/12' },
  image: { icon: Image, color: 'text-emerald-500 bg-emerald-500/12' },
  book: { icon: BookOpen, color: 'text-orange-500 bg-orange-500/12' },
  document: { icon: FileText, color: 'text-sky-500 bg-sky-500/12' },
  archive: { icon: FileArchive, color: 'text-yellow-600 bg-yellow-500/12' },
  software: { icon: AppWindow, color: 'text-cyan-600 bg-cyan-500/12' },
  subtitle: { icon: Captions, color: 'text-slate-500 bg-slate-500/12' },
  torrent: { icon: Magnet, color: 'text-rose-500 bg-rose-500/12' },
}
export function kindStyle(kind: string) { return MAP[kind] || { icon: File, color: 'text-muted bg-surface-2' } }

export function FileIcon({ kind, className }: { kind: string; className?: string }) {
  const { icon: I, color } = kindStyle(kind)
  return <span className={cn('flex shrink-0 items-center justify-center rounded-lg', color, className || 'size-9')}><I className="size-[55%]" /></span>
}

/** Thumbnail with graceful fallback to a big kind icon. */
export function Thumb({ id, kind, className }: { id: number | null; kind: string; className?: string }) {
  const [failed, setFailed] = useState(false)
  const [loaded, setLoaded] = useState(false)
  const { icon: I, color } = kindStyle(kind)
  const canThumb = !!id && ['image', 'video', 'audio'].includes(kind) && !failed
  return (
    <div className={cn('relative flex items-center justify-center overflow-hidden', color, className)}>
      <I className={cn('size-1/3 transition-opacity', canThumb && loaded && 'opacity-0')} strokeWidth={1.5} />
      {canThumb && <img loading="lazy" src={thumbUrl(id!)} onLoad={() => setLoaded(true)} onError={() => setFailed(true)} className={cn('absolute inset-0 size-full object-cover transition-opacity duration-300', loaded ? 'opacity-100' : 'opacity-0')} />}
    </div>
  )
}
