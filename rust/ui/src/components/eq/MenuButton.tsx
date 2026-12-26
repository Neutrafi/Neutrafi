import { useId, useRef, useState, type ReactNode } from 'react'
import { Button, type ButtonProps } from '@/components/ui/button'
import { useOpenMenu } from '@/hooks/useOpenMenu'
import { moveInMenu } from '@/lib/menuKeys'
import { cn } from '@/lib/utils'

interface MenuItem {
  label: string
  onSelect: () => void
  danger?: boolean
  disabled?: boolean
}

interface MenuButtonProps {
  /** Accessible name of the trigger. */
  label: string
  children: ReactNode
  items: MenuItem[]
  variant?: ButtonProps['variant']
  size?: ButtonProps['size']
  align?: 'left' | 'right'
  disabled?: boolean
}

/** A button that opens a short list of actions. Escape, a click outside or Tab closes it. */
export function MenuButton({
  label,
  children,
  items,
  variant = 'secondary',
  size = 'sm',
  align = 'right',
  disabled,
}: MenuButtonProps) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const menuId = useId()

  useOpenMenu(open, rootRef, triggerRef, setOpen)

  return (
    <div ref={rootRef} className="relative inline-flex">
      <Button
        ref={triggerRef}
        type="button"
        variant={variant}
        size={size}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        disabled={disabled}
        onClick={() => setOpen((value) => !value)}
      >
        {children}
      </Button>
      {open && (
        <div
          id={menuId}
          role="menu"
          aria-label={label}
          onKeyDown={moveInMenu}
          className={cn(
            'nf-menu absolute top-full z-20 mt-1.5',
            align === 'right' ? 'right-0' : 'left-0',
          )}
        >
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              disabled={item.disabled}
              onClick={() => {
                setOpen(false)
                item.onSelect()
              }}
              data-danger={item.danger || undefined}
              className="nf-menu-item"
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
