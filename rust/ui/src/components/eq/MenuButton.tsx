import { Check } from 'lucide-react'
import { useId, useRef, useState, type ReactNode } from 'react'
import { Button, type ButtonProps } from '@/components/ui/button'
import { useOpenMenu } from '@/hooks/useOpenMenu'
import { moveInMenu } from '@/lib/menuKeys'
import { cn } from '@/lib/utils'

interface MenuItem {
  /** Tells items with the same label apart. */
  id?: string
  label: string
  /** One of several to choose from, and whether it is the chosen one. */
  checked?: boolean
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
  className?: string
  /**
   * Opens beside the positioned box around the button, not under the button, so
   * a list that scrolls does not cut the menu.
   */
  flyout?: boolean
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
  className,
  flyout = false,
}: MenuButtonProps) {
  const [open, setOpen] = useState(false)
  const [top, setTop] = useState(0)
  const rootRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const menuId = useId()

  useOpenMenu(open, rootRef, triggerRef, setOpen)

  return (
    <div ref={rootRef} className={cn('inline-flex min-w-0', !flyout && 'relative')}>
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
        className={className}
        onClick={() => {
          const button = triggerRef.current
          if (flyout && button?.offsetParent) {
            const host = button.offsetParent.getBoundingClientRect().top
            // Beside the button, but never below the window.
            const at = Math.min(button.getBoundingClientRect().top, window.innerHeight - 240)
            setTop(at - host)
          }
          setOpen((value) => !value)
        }}
      >
        {children}
      </Button>
      {open && (
        <div
          id={menuId}
          role="menu"
          aria-label={label}
          onKeyDown={moveInMenu}
          style={flyout ? { top } : undefined}
          className={cn(
            'nf-menu absolute z-20 max-h-[232px] overflow-y-auto [&>*]:shrink-0',
            flyout
              ? 'left-[calc(100%+8px)] w-max'
              : ['top-full mt-1.5', align === 'right' ? 'right-0' : 'left-0'],
          )}
        >
          {items.map((item) => (
            <button
              key={item.id ?? item.label}
              type="button"
              role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
              aria-checked={item.checked}
              disabled={item.disabled}
              onClick={() => {
                setOpen(false)
                item.onSelect()
              }}
              data-danger={item.danger || undefined}
              className="nf-menu-item"
            >
              {item.checked !== undefined && (
                <Check
                  className={cn('h-3 w-3 shrink-0', !item.checked && 'invisible')}
                  aria-hidden="true"
                />
              )}
              <span className="truncate">{item.label}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
