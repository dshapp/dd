import { createContext, forwardRef, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react'
import { createPortal } from 'react-dom'
import { Check, ChevronDown, CircleAlert, CircleCheck, Info, LoaderCircle, X } from 'lucide-react'

export function cn(...c: (string | false | null | undefined)[]) {
  return c.filter(Boolean).join(' ')
}

// ------------------------------------------------------------------ media query
export function useMedia(q: string) {
  const [m, setM] = useState(() => typeof window !== 'undefined' && window.matchMedia(q).matches)
  useEffect(() => {
    const mq = window.matchMedia(q)
    const f = () => setM(mq.matches)
    mq.addEventListener('change', f)
    return () => mq.removeEventListener('change', f)
  }, [q])
  return m
}
export const useIsMobile = () => !useMedia('(min-width: 768px)')

// ------------------------------------------------------------------ button
type BtnVariant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'soft'
type BtnSize = 'sm' | 'md' | 'lg' | 'icon' | 'icon-sm'
const btnBase = 'inline-flex items-center justify-center gap-1.5 rounded-lg font-medium transition-colors select-none whitespace-nowrap disabled:opacity-50 disabled:pointer-events-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-primary active:scale-[0.98]'
const btnVariants: Record<BtnVariant, string> = {
  primary: 'bg-primary text-primary-fg hover:brightness-110 shadow-sm',
  secondary: 'bg-surface border border-line hover:bg-surface-2',
  ghost: 'hover:bg-surface-2 text-fg',
  danger: 'bg-danger text-white hover:brightness-110',
  soft: 'bg-primary-soft text-primary hover:brightness-110',
}
const btnSizes: Record<BtnSize, string> = {
  sm: 'h-8 px-2.5 text-[13px]',
  md: 'h-9 px-3.5 text-sm',
  lg: 'h-11 px-5 text-[15px]',
  icon: 'h-9 w-9',
  'icon-sm': 'h-8 w-8',
}
export type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { variant?: BtnVariant; size?: BtnSize; loading?: boolean; icon?: ReactNode }
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button({ variant = 'secondary', size = 'md', loading, icon, className, children, disabled, ...p }, ref) {
  return (
    <button ref={ref} type="button" className={cn(btnBase, btnVariants[variant], btnSizes[size], className)} disabled={disabled || loading} {...p}>
      {loading ? <LoaderCircle className="size-4 animate-spin" /> : icon}
      {children}
    </button>
  )
})

export function IconButton({ label, className, size = 'icon', variant = 'ghost', ...p }: ButtonProps & { label: string }) {
  return <Button aria-label={label} title={label} size={size} variant={variant} className={cn('text-muted hover:text-fg', className)} {...p} />
}

// ------------------------------------------------------------------ form controls
const fieldBase = 'w-full rounded-lg border border-line bg-surface px-3 text-[15px] sm:text-sm text-fg placeholder:text-muted/70 outline-none transition focus:border-primary focus:ring-3 focus:ring-primary/15 disabled:opacity-60'
export const Input = forwardRef<HTMLInputElement, InputHTMLAttributes<HTMLInputElement> & { icon?: ReactNode }>(function Input({ className, icon, ...p }, ref) {
  if (!icon) return <input ref={ref} className={cn(fieldBase, 'h-10 sm:h-9', className)} {...p} />
  return (
    <div className={cn('relative', className)}>
      <span className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted">{icon}</span>
      <input ref={ref} className={cn(fieldBase, 'h-10 sm:h-9 pl-9')} {...p} />
    </div>
  )
})
export const Textarea = forwardRef<HTMLTextAreaElement, TextareaHTMLAttributes<HTMLTextAreaElement>>(function Textarea({ className, ...p }, ref) {
  return <textarea ref={ref} className={cn(fieldBase, 'py-2 leading-relaxed resize-y', className)} {...p} />
})
export function Select({ className, options, ...p }: SelectHTMLAttributes<HTMLSelectElement> & { options: { value: string; label: string }[] }) {
  return (
    <div className={cn('relative', className)}>
      <select className={cn(fieldBase, 'h-10 sm:h-9 appearance-none pr-8 cursor-pointer')} {...p}>
        {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
      </select>
      <ChevronDown className="pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 text-muted" />
    </div>
  )
}
export function Field({ label, hint, children, className }: { label: ReactNode; hint?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <label className={cn('block', className)}>
      <span className="mb-1.5 block text-[13px] font-medium text-fg/90">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-xs text-muted">{hint}</span>}
    </label>
  )
}
export function Switch({ checked, onChange, label, hint, disabled }: { checked: boolean; onChange: (v: boolean) => void; label?: ReactNode; hint?: ReactNode; disabled?: boolean }) {
  return (
    <label className={cn('flex items-start justify-between gap-4 py-1', disabled && 'opacity-60')}>
      {label && <span className="min-w-0"><span className="block text-sm">{label}</span>{hint && <span className="block text-xs text-muted mt-0.5">{hint}</span>}</span>}
      <button type="button" role="switch" aria-checked={checked} disabled={disabled} onClick={() => onChange(!checked)}
        className={cn('relative mt-0.5 h-6 w-10 shrink-0 rounded-full transition-colors', checked ? 'bg-primary' : 'bg-surface-3')}>
        <span className={cn('absolute top-0.5 left-0.5 size-5 rounded-full bg-white shadow transition-transform', checked && 'translate-x-4')} />
      </button>
    </label>
  )
}
export function Checkbox({ checked, onChange, label, indeterminate }: { checked: boolean; onChange: (v: boolean) => void; label?: ReactNode; indeterminate?: boolean }) {
  return (
    <label className="inline-flex cursor-pointer items-center gap-2 text-sm select-none" onClick={(e) => e.stopPropagation()}>
      <button type="button" role="checkbox" aria-checked={indeterminate ? 'mixed' : checked} onClick={() => onChange(!checked)}
        className={cn('flex size-[18px] shrink-0 items-center justify-center rounded-[5px] border transition', checked || indeterminate ? 'border-primary bg-primary text-white' : 'border-line bg-surface hover:border-muted')}>
        {indeterminate ? <span className="h-0.5 w-2 rounded bg-white" /> : checked && <Check className="size-3.5" strokeWidth={3} />}
      </button>
      {label}
    </label>
  )
}

// ------------------------------------------------------------------ display
const badgeTones = {
  default: 'bg-surface-2 text-muted',
  primary: 'bg-primary-soft text-primary',
  success: 'bg-success/12 text-success',
  warning: 'bg-warning/12 text-warning',
  danger: 'bg-danger/12 text-danger',
}
export function Badge({ tone = 'default', className, children }: { tone?: keyof typeof badgeTones; className?: string; children: ReactNode }) {
  return <span className={cn('inline-flex h-5 items-center gap-1 rounded-md px-1.5 text-[11px] font-medium whitespace-nowrap', badgeTones[tone], className)}>{children}</span>
}
export function Progress({ value, tone = 'primary', active, className }: { value: number; tone?: 'primary' | 'success' | 'danger' | 'warning' | 'muted'; active?: boolean; className?: string }) {
  const color = { primary: 'bg-primary', success: 'bg-success', danger: 'bg-danger', warning: 'bg-warning', muted: 'bg-muted/50' }[tone]
  return (
    <div className={cn('h-1.5 w-full overflow-hidden rounded-full bg-surface-3', className)}>
      <div className={cn('h-full rounded-full transition-[width] duration-500', color, active && 'progress-active')} style={{ width: Math.max(0, Math.min(100, value)) + '%' }} />
    </div>
  )
}
export function Spinner({ className }: { className?: string }) {
  return <LoaderCircle className={cn('size-5 animate-spin text-muted', className)} />
}
export function Empty({ icon, title, children }: { icon?: ReactNode; title: ReactNode; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-16 text-center">
      {icon && <div className="mb-3 flex size-14 items-center justify-center rounded-2xl bg-surface-2 text-muted [&_svg]:size-7">{icon}</div>}
      <div className="font-medium">{title}</div>
      {children && <div className="mt-1 max-w-sm text-sm text-muted">{children}</div>}
    </div>
  )
}
export function Card({ className, children, title, extra }: { className?: string; children: ReactNode; title?: ReactNode; extra?: ReactNode }) {
  return (
    <section className={cn('rounded-xl border border-line bg-surface', className)}>
      {(title || extra) && <header className="flex items-center justify-between gap-3 border-b border-line px-4 py-3"><h3 className="text-[15px] font-semibold">{title}</h3>{extra}</header>}
      {children}
    </section>
  )
}
export function Segmented<T extends string>({ value, onChange, options, className, size = 'md' }: { value: T; onChange: (v: T) => void; options: { value: T; label: ReactNode; count?: number }[]; className?: string; size?: 'sm' | 'md' }) {
  return (
    <div className={cn('no-scrollbar flex max-w-full gap-1 overflow-x-auto rounded-lg bg-surface-2 p-1', className)}>
      {options.map((o) => (
        <button key={o.value} type="button" onClick={() => onChange(o.value)}
          className={cn('shrink-0 rounded-md px-3 font-medium transition', size === 'sm' ? 'h-7 text-[13px]' : 'h-8 text-sm', value === o.value ? 'bg-surface text-fg shadow-sm' : 'text-muted hover:text-fg')}>
          {o.label}{o.count !== undefined && <span className="ml-1 text-xs text-muted">{o.count}</span>}
        </button>
      ))}
    </div>
  )
}
export function Chip({ active, onClick, children }: { active?: boolean; onClick?: () => void; children: ReactNode }) {
  return (
    <button type="button" onClick={onClick}
      className={cn('h-8 shrink-0 rounded-full border px-3 text-[13px] font-medium transition', active ? 'border-primary bg-primary-soft text-primary' : 'border-line bg-surface text-muted hover:text-fg')}>
      {children}
    </button>
  )
}
export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="rounded border border-line bg-surface-2 px-1.5 font-mono text-[11px] text-muted">{children}</kbd>
}

// ------------------------------------------------------------------ modal / bottom sheet (native <dialog>)
export function Modal({ open, onClose, title, children, footer, size = 'md', className, bodyClassName, fullscreenOnMobile }: {
  open: boolean; onClose: () => void; title?: ReactNode; children: ReactNode; footer?: ReactNode; size?: 'sm' | 'md' | 'lg' | 'xl'; className?: string; bodyClassName?: string; fullscreenOnMobile?: boolean
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const d = ref.current
    if (!d) return
    if (open && !d.open) d.showModal()
    if (!open && d.open) d.close()
  }, [open])
  const widths = { sm: 'sm:max-w-sm', md: 'sm:max-w-lg', lg: 'sm:max-w-2xl', xl: 'sm:max-w-5xl' }
  return (
    <dialog ref={ref} onClose={onClose} onCancel={(e) => { e.preventDefault(); onClose() }}
      onClick={(e) => { if (e.target === ref.current) onClose() }}
      className={cn('sheet m-0 w-full max-w-none bg-transparent p-0 backdrop:bg-black/40',
        'fixed inset-x-0 bottom-0 top-auto sm:inset-0 sm:m-auto sm:h-fit',
        fullscreenOnMobile ? 'max-sm:top-0 max-sm:h-full max-sm:max-h-none' : 'max-h-[92dvh]', widths[size])}>
      {open && (
        <div className={cn('flex max-h-[inherit] flex-col overflow-hidden border border-line bg-surface shadow-2xl',
          fullscreenOnMobile ? 'max-sm:h-full max-sm:rounded-none sm:max-h-[90dvh] sm:rounded-2xl' : 'max-h-[92dvh] rounded-t-2xl sm:max-h-[90dvh] sm:rounded-2xl', className)}>
          {!fullscreenOnMobile && <div className="mx-auto mt-2 h-1 w-10 shrink-0 rounded-full bg-surface-3 sm:hidden" />}
          {title !== undefined && (
            <div className="flex shrink-0 items-center justify-between gap-3 px-5 pb-2 pt-3 sm:pt-4 pt-safe">
              <h2 className="min-w-0 truncate text-base font-semibold">{title}</h2>
              <IconButton label="关闭" icon={<X className="size-5" />} onClick={onClose} className="-mr-2" />
            </div>
          )}
          <div className={cn('min-h-0 flex-1 overflow-y-auto px-5 pb-5', bodyClassName)}>{children}</div>
          {footer && <div className="flex shrink-0 justify-end gap-2 border-t border-line px-5 py-3 pb-safe sm:pb-3">{footer}</div>}
        </div>
      )}
    </dialog>
  )
}

// ------------------------------------------------------------------ menu (popover on desktop, action sheet on mobile)
export type MenuItem = { label: ReactNode; icon?: ReactNode; onClick: () => void; danger?: boolean; hidden?: boolean; divider?: boolean }
export function Menu({ trigger, items, align = 'end' }: { trigger: (open: (e: React.MouseEvent | { currentTarget: Element; clientX?: number; clientY?: number }) => void) => ReactNode; items: MenuItem[]; align?: 'start' | 'end' }) {
  const [pos, setPos] = useState<{ x: number; y: number; up: boolean } | null>(null)
  const mobile = useIsMobile()
  const visible = items.filter((i) => !i.hidden)
  const open = (e: React.MouseEvent | { currentTarget: Element; clientX?: number; clientY?: number }) => {
    const r = e.currentTarget.getBoundingClientRect()
    const atPointer = 'type' in e && e.type === 'contextmenu'
    const x = atPointer ? (e as React.MouseEvent).clientX : align === 'end' ? r.right : r.left
    const y = atPointer ? (e as React.MouseEvent).clientY : r.bottom + 4
    setPos({ x, y, up: y > window.innerHeight - 260 })
  }
  const close = () => setPos(null)
  const run = (i: MenuItem) => { close(); setTimeout(i.onClick, 0) }
  return (
    <>
      {trigger(open)}
      {mobile ? (
        <Modal open={!!pos} onClose={close} bodyClassName="px-2 pb-3 pb-safe">
          <div className="pt-2">
            {visible.map((i, k) => (
              <button key={k} type="button" onClick={() => run(i)} className={cn('flex w-full items-center gap-3 rounded-lg px-4 py-3.5 text-left text-[15px] active:bg-surface-2', i.danger && 'text-danger', i.divider && 'mt-1 border-t border-line')}>
                <span className="text-muted [&_svg]:size-5">{i.icon}</span>{i.label}
              </button>
            ))}
          </div>
        </Modal>
      ) : pos && createPortal(
        <div className="fixed inset-0 z-50" onClick={close} onContextMenu={(e) => { e.preventDefault(); close() }}>
          <div className="absolute min-w-44 rounded-xl border border-line bg-surface p-1 shadow-xl animate-toast"
            style={{ left: align === 'end' ? undefined : pos.x, right: align === 'end' ? Math.max(8, window.innerWidth - pos.x) : undefined, top: pos.up ? undefined : pos.y, bottom: pos.up ? window.innerHeight - pos.y + 8 : undefined }}
            onClick={(e) => e.stopPropagation()}>
            {visible.map((i, k) => (
              <button key={k} type="button" onClick={() => run(i)} className={cn('flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm hover:bg-surface-2', i.danger && 'text-danger', i.divider && 'mt-1 border-t border-line')}>
                <span className="text-muted [&_svg]:size-4">{i.icon}</span>{i.label}
              </button>
            ))}
          </div>
        </div>,
        document.body,
      )}
    </>
  )
}

// ------------------------------------------------------------------ toast
type Toast = { id: number; tone: 'success' | 'error' | 'info'; text: ReactNode; action?: { label: string; onClick: () => void } }
let toastId = 0
const toastListeners = new Set<(t: Toast[]) => void>()
let toasts: Toast[] = []
function emitToasts() { toastListeners.forEach((l) => l(toasts)) }
function pushToast(t: Omit<Toast, 'id'>, ms = 3500) {
  const id = ++toastId
  toasts = [...toasts.slice(-3), { ...t, id }]
  emitToasts()
  setTimeout(() => { toasts = toasts.filter((x) => x.id !== id); emitToasts() }, t.tone === 'error' ? ms + 2000 : ms)
}
export const toast = {
  success: (text: ReactNode, action?: Toast['action']) => pushToast({ tone: 'success', text, action }),
  error: (text: ReactNode) => pushToast({ tone: 'error', text }),
  info: (text: ReactNode) => pushToast({ tone: 'info', text }),
}
export function Toaster() {
  const [list, setList] = useState<Toast[]>([])
  useEffect(() => { toastListeners.add(setList); return () => { toastListeners.delete(setList) } }, [])
  return createPortal(
    <div className="pointer-events-none fixed inset-x-0 top-0 z-[100] flex flex-col items-center gap-2 p-3 pt-safe sm:items-end sm:p-5">
      {list.map((t) => (
        <div key={t.id} className="animate-toast pointer-events-auto flex w-full max-w-sm items-start gap-2.5 rounded-xl border border-line bg-surface px-3.5 py-3 text-sm shadow-lg">
          {t.tone === 'success' ? <CircleCheck className="mt-px size-[18px] shrink-0 text-success" /> : t.tone === 'error' ? <CircleAlert className="mt-px size-[18px] shrink-0 text-danger" /> : <Info className="mt-px size-[18px] shrink-0 text-primary" />}
          <div className="min-w-0 flex-1 break-words">{t.text}</div>
          {t.action && <button className="shrink-0 font-medium text-primary" onClick={t.action.onClick}>{t.action.label}</button>}
        </div>
      ))}
    </div>,
    document.body,
  )
}

// ------------------------------------------------------------------ imperative confirm / prompt
type DialogReq = { kind: 'confirm' | 'prompt'; title: ReactNode; body?: ReactNode; okText?: string; danger?: boolean; initial?: string; placeholder?: string; check?: string; resolve: (v: any) => void }
const DialogCtx = createContext<(r: DialogReq) => void>(() => {})
export function DialogHost({ children }: { children: ReactNode }) {
  const [req, setReq] = useState<DialogReq | null>(null)
  const [val, setVal] = useState('')
  const [checked, setChecked] = useState(false)
  const [busy, setBusy] = useState(false)
  const open = useCallback((r: DialogReq) => { setVal(r.initial || ''); setChecked(false); setReq(r) }, [])
  const done = (ok: boolean) => {
    if (!req) return
    req.resolve(ok ? (req.kind === 'prompt' ? val : req.check ? { ok: true, checked } : true) : req.kind === 'prompt' ? null : req.check ? { ok: false, checked } : false)
    setReq(null); setBusy(false)
  }
  return (
    <DialogCtx.Provider value={open}>
      {children}
      <Modal open={!!req} onClose={() => done(false)} title={req?.title} size="sm"
        footer={<><Button onClick={() => done(false)}>取消</Button><Button variant={req?.danger ? 'danger' : 'primary'} loading={busy} onClick={() => done(true)}>{req?.okText || '确定'}</Button></>}>
        {req?.body && <div className="text-sm text-muted">{req.body}</div>}
        {req?.kind === 'prompt' && (
          <form onSubmit={(e) => { e.preventDefault(); done(true) }} className="mt-1">
            <Input autoFocus value={val} placeholder={req.placeholder} onChange={(e) => setVal(e.target.value)} onFocus={(e) => { const i = e.target.value.lastIndexOf('.'); e.target.setSelectionRange(0, i > 0 ? i : e.target.value.length) }} />
          </form>
        )}
        {req?.check && <div className="mt-3"><Checkbox checked={checked} onChange={setChecked} label={req.check} /></div>}
      </Modal>
    </DialogCtx.Provider>
  )
}
export function useDialogs() {
  const open = useContext(DialogCtx)
  return {
    confirm: (o: { title: ReactNode; body?: ReactNode; okText?: string; danger?: boolean }) => new Promise<boolean>((resolve) => open({ kind: 'confirm', ...o, resolve })),
    confirmWithCheck: (o: { title: ReactNode; body?: ReactNode; okText?: string; danger?: boolean; check: string }) => new Promise<{ ok: boolean; checked: boolean }>((resolve) => open({ kind: 'confirm', ...o, resolve })),
    prompt: (o: { title: ReactNode; initial?: string; placeholder?: string; okText?: string }) => new Promise<string | null>((resolve) => open({ kind: 'prompt', ...o, resolve })),
  }
}

// ------------------------------------------------------------------ misc hooks
export function useLongPress(cb: (e: { currentTarget: Element }) => void, ms = 450) {
  const t = useRef<number | undefined>(undefined)
  const fired = useRef(false)
  const start = (e: React.TouchEvent) => {
    fired.current = false
    const target = e.currentTarget
    t.current = window.setTimeout(() => { fired.current = true; navigator.vibrate?.(10); cb({ currentTarget: target }) }, ms)
  }
  const cancel = () => clearTimeout(t.current)
  return { onTouchStart: start, onTouchEnd: cancel, onTouchMove: cancel, onClickCapture: (e: React.MouseEvent) => { if (fired.current) { e.stopPropagation(); e.preventDefault(); fired.current = false } } }
}

export function usePersisted<T>(key: string, initial: T): [T, (v: T) => void] {
  const [v, setV] = useState<T>(() => { try { const s = localStorage.getItem(key); return s ? JSON.parse(s) : initial } catch { return initial } })
  return [v, (x: T) => { setV(x); localStorage.setItem(key, JSON.stringify(x)) }]
}

export function useInterval(cb: () => void, ms: number) {
  const ref = useRef(cb)
  useLayoutEffect(() => { ref.current = cb })
  useEffect(() => { const t = setInterval(() => ref.current(), ms); return () => clearInterval(t) }, [ms])
}

export function PageHeader({ title, sub, actions }: { title: ReactNode; sub?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-4 flex flex-wrap items-end justify-between gap-3">
      <div className="min-w-0">
        <h1 className="hidden text-2xl font-semibold tracking-tight md:block">{title}</h1>
        {sub && <p className="mt-0.5 text-sm text-muted">{sub}</p>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </div>
  )
}
