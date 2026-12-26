import { useEffect, type RefObject } from 'react'

/**
 * While a menu is open its first item takes the focus, and Escape, a click
 * outside or a focus that moves on close it. `root` holds the menu and its
 * button, so a click on the button is left to the button.
 */
export function useOpenMenu(
  open: boolean,
  root: RefObject<HTMLElement | null>,
  trigger: RefObject<HTMLElement | null>,
  setOpen: (open: boolean) => void,
): void {
  useEffect(() => {
    const element = root.current
    if (!open || !element) return
    const outside = (target: EventTarget | null) => !element.contains(target as Node)
    const onPointer = (event: PointerEvent) => {
      if (outside(event.target)) setOpen(false)
    }
    const onFocusOut = (event: FocusEvent) => {
      // No target: the window lost the focus, or the focused item was removed.
      if (event.relatedTarget && outside(event.relatedTarget)) setOpen(false)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.stopPropagation()
      setOpen(false)
      trigger.current?.focus()
    }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey, true)
    element.addEventListener('focusout', onFocusOut)
    element.querySelector<HTMLElement>('[role^="menuitem"]:not([disabled])')?.focus()
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey, true)
      element.removeEventListener('focusout', onFocusOut)
    }
  }, [open, root, setOpen, trigger])
}
