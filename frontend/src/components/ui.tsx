// From VisualCI (Apache-2.0), changed: no build, snapshot or review pills.
import { useEffect, useId, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from 'react'
import { CheckIcon, CopyIcon, QuestionIcon, WarningCircleIcon } from '@phosphor-icons/react'
import { errorMessage } from '../api/client'

export type Tone = 'neutral' | 'changed' | 'added' | 'removed' | 'info' | 'accent'

export function Pill({ tone = 'neutral', children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return (
    <span className="pill" data-tone={tone} title={title}>
      {children}
    </span>
  )
}

export function Spinner({ small }: { small?: boolean }) {
  return <span className={small ? 'spinner spinner-sm' : 'spinner'} role="status" aria-label="Loading" />
}

export function Skeleton({ lines = 3, height }: { lines?: number; height?: number }) {
  return (
    <div className="skeleton-stack" aria-busy="true" aria-label="Loading">
      {Array.from({ length: lines }, (_, i) => (
        <div key={i} className="skeleton" style={{ height: height ?? 18, width: i === lines - 1 ? '62%' : '100%' }} />
      ))}
    </div>
  )
}

export function ErrorBox({ error, title = 'Couldn’t load this' }: { error: unknown; title?: string }) {
  return (
    <div className="notice" data-tone="removed" role="alert">
      <WarningCircleIcon size={18} weight="bold" aria-hidden />
      <div>
        <strong>{title}</strong>
        <div>{errorMessage(error)}</div>
      </div>
    </div>
  )
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <h3>{title}</h3>
      {children}
    </div>
  )
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger' | 'approve'
  size?: 'sm' | 'md'
  loading?: boolean
}

export function Button({
  variant = 'secondary',
  size = 'md',
  loading,
  children,
  disabled,
  className,
  ...rest
}: ButtonProps) {
  return (
    <button
      type="button"
      {...rest}
      disabled={disabled || loading}
      data-loading={loading || undefined}
      className={['btn', `btn-${variant}`, size === 'sm' ? 'btn-sm' : '', className ?? ''].join(' ')}
    >
      {loading && <Spinner small />}
      {children}
    </button>
  )
}

export function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  return (
    <Button
      size="sm"
      variant="ghost"
      aria-label={copied ? 'Copied' : label}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          window.clearTimeout(timer.current)
          timer.current = window.setTimeout(() => setCopied(false), 1600)
        } catch {
          // Clipboard blocked (insecure origin): the text stays selectable.
        }
      }}
    >
      {copied ? <CheckIcon size={14} weight="bold" /> : <CopyIcon size={14} />}
      {copied ? 'Copied' : label}
    </Button>
  )
}

export function Avatar({ name, url, size = 26 }: { name: string; url: string | null; size?: number }) {
  if (url) return <img className="avatar" src={url} alt="" width={size} height={size} />
  return (
    <span className="avatar avatar-initial" style={{ width: size, height: size }} aria-hidden>
      {name.slice(0, 1).toUpperCase()}
    </span>
  )
}

/**
 * A small (?) with one short sentence in a tooltip, for the rare thing that needs explaining. It's a button, so it
 * takes keyboard focus, and the tooltip describes it for screen readers. The tooltip opens on hover, focus or a tap,
 * and sits above the button (below when there's no room), always inside the screen: near the edge of a phone it
 * shifts in rather than being cut off. Closed, it takes no space.
 */
export function Help({ children, label = 'What is this?' }: { children: ReactNode; label?: string }) {
  const id = useId()
  const button = useRef<HTMLButtonElement>(null)
  const tip = useRef<HTMLSpanElement>(null)
  const [open, setOpen] = useState(false)
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null)
  useLayoutEffect(() => {
    if (!open || !button.current || !tip.current) return setPlace(null)
    const b = button.current.getBoundingClientRect()
    const t = tip.current.getBoundingClientRect()
    const margin = 8
    const left = Math.min(Math.max(b.left + b.width / 2 - t.width / 2, margin), window.innerWidth - t.width - margin)
    const above = b.top - t.height - 6
    setPlace({ left: Math.max(left, margin), top: above >= margin ? above : b.bottom + 6 })
  }, [open])
  useEffect(() => {
    if (!open) return
    const close = () => setOpen(false)
    const key = (e: KeyboardEvent) => e.key === 'Escape' && close()
    window.addEventListener('scroll', close, { passive: true, capture: true })
    window.addEventListener('resize', close)
    window.addEventListener('keydown', key)
    return () => {
      window.removeEventListener('scroll', close, { capture: true })
      window.removeEventListener('resize', close)
      window.removeEventListener('keydown', key)
    }
  }, [open])
  return (
    <span className="help" onMouseEnter={() => setOpen(true)} onMouseLeave={() => setOpen(false)}>
      <button
        ref={button}
        type="button"
        className="help-btn"
        aria-label={label}
        aria-describedby={id}
        aria-expanded={open}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onClick={() => setOpen((o) => !o)}
      >
        <QuestionIcon size={14} weight="bold" aria-hidden />
      </button>
      <span
        ref={tip}
        role="tooltip"
        id={id}
        className="help-tip"
        data-open={open || undefined}
        style={place ? { left: place.left, top: place.top } : undefined}
      >
        {children}
      </span>
    </span>
  )
}

export function Field({
  label,
  hint,
  error,
  htmlFor,
  children,
}: {
  label: string
  hint?: ReactNode
  error?: string | null
  htmlFor: string
  children: ReactNode
}) {
  return (
    <div className="field">
      <span className="field-label">
        <label htmlFor={htmlFor}>{label}</label>
        {hint && <Help label={`About ${label.toLowerCase()}`}>{hint}</Help>}
      </span>
      {children}
      {error && (
        <div className="field-error" role="alert">
          {error}
        </div>
      )}
    </div>
  )
}

/** A table that scrolls sideways when the screen is narrower than it: a named region the keyboard can reach, so
 * someone without a pointer can scroll it too (WCAG 2.1.1). */
export function TableWrap({ label, children }: { label: string; children: ReactNode }) {
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- a scrolling region must take focus to be scrolled by keyboard
    <div className="table-wrap" role="region" aria-label={label} tabIndex={0}>
      {children}
    </div>
  )
}
