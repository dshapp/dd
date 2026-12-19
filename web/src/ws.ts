import { useEffect, useRef } from 'react'
import { auth } from './api'

type Handler = (ev: any) => void
const handlers = new Set<Handler>()
let sock: WebSocket | null = null
let retry = 1000

function connect() {
  if (!auth.token || sock) return
  const proto = location.protocol === 'https:' ? 'wss' : 'ws'
  sock = new WebSocket(`${proto}://${location.host}/api/ws?token=${encodeURIComponent(auth.token)}`)
  sock.onmessage = (m) => { try { const ev = JSON.parse(m.data); handlers.forEach(h => h(ev)) } catch { /* ignore */ } }
  sock.onopen = () => { retry = 1000 }
  sock.onclose = () => {
    sock = null
    if (handlers.size && auth.token) setTimeout(connect, retry)
    retry = Math.min(retry * 2, 15000)
  }
}

export function disconnect() { sock?.close(); sock = null }

/** Subscribe to server push events for the lifetime of a component. */
export function useEvents(h: Handler) {
  const ref = useRef(h)
  ref.current = h
  useEffect(() => {
    const f: Handler = (e) => ref.current(e)
    handlers.add(f)
    connect()
    return () => { handlers.delete(f) }
  }, [])
}
