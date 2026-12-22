/** What side panels and dialogs share. */

/** How many open panels and dialogs are holding the page still. */
let holders = 0;

/**
 * Keeps the page behind a modal from scrolling until the returned function is
 * called. The room of a vanished scrollbar is kept, so nothing shifts.
 */
export function lockScroll(): () => void {
  const page = document.documentElement;
  if (holders++ === 0) {
    page.style.paddingRight = `${innerWidth - page.clientWidth}px`;
    page.style.overflow = 'hidden';
  }
  return () => {
    if (--holders === 0) {
      page.style.paddingRight = '';
      page.style.overflow = '';
    }
  };
}

/**
 * For a modal's `onkeydown`: Esc asks to close, and whoever opened it decides.
 * Left to itself the browser closes it, at the latest on a second Esc, even
 * when the answer is no.
 */
export function askOnEscape(event: KeyboardEvent & { currentTarget: HTMLElement }, close: () => void) {
  if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
  // An open menu inside goes first; the browser closes it.
  if (event.currentTarget.querySelector(':popover-open')) return;
  event.preventDefault();
  if (!event.repeat) close();
}
