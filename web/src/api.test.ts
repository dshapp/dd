import { describe, expect, it } from 'vitest'
import { choosePlayback, eta, fmtBytes, fmtDuration, encodePath } from './api'

const item = (o: any) => ({ id: 1, rel_path: 'a', name: 'a', category: '', kind: 'video', ext: 'mp4', size: 1, mtime: 0, added_at: '', duration: 10, width: null, height: null, vcodec: 'h264', acodec: 'aac', ...o })

describe('format', () => {
  it('bytes', () => {
    expect(fmtBytes(0)).toBe('0 B')
    expect(fmtBytes(1023)).toBe('1023 B')
    expect(fmtBytes(1536)).toBe('1.5 KB')
    expect(fmtBytes(5 * 1024 ** 3)).toBe('5.0 GB')
    expect(fmtBytes(200 * 1024 ** 2)).toBe('200 MB')
  })
  it('duration', () => {
    expect(fmtDuration(65)).toBe('1:05')
    expect(fmtDuration(3725)).toBe('1:02:05')
    expect(fmtDuration(null)).toBe('∞')
    expect(eta(100, 50, 0)).toBeNull()
    expect(eta(100, 50, 10)).toBe(5)
  })
  it('paths', () => {
    expect(encodePath('Movies/A B (2020)/x#1.mkv')).toBe('Movies/A%20B%20(2020)/x%231.mkv')
  })
})

describe('choosePlayback', () => {
  it('direct when playable', () => {
    expect(choosePlayback({ browser_playable: true, hls: '/h', direct: '/d', item: item({}) }, () => false)).toEqual({ mode: 'direct', url: '/d' })
  })
  it('hls for unsupported codecs', () => {
    expect(choosePlayback({ browser_playable: false, hls: '/h', direct: '/d', item: item({ ext: 'mkv', vcodec: 'hevc', acodec: 'dts' }) }, () => true)).toEqual({ mode: 'hls', url: '/h' })
  })
  it('mkv direct when browser supports it', () => {
    expect(choosePlayback({ browser_playable: false, hls: '/h', direct: '/d', item: item({ ext: 'mkv' }) }, () => true).mode).toBe('direct')
  })
  it('falls back to direct without transcoder', () => {
    expect(choosePlayback({ browser_playable: false, hls: null, direct: '/d', item: item({ ext: 'avi' }) }, () => false).mode).toBe('direct')
  })
})
