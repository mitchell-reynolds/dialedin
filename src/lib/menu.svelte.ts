// One small menu at a time: the pomos to add, or the minutes to add to a
// block. It stays until something in it is chosen, or until a press anywhere
// else.

export interface MenuItem {
  label: string;
  /** Said after the label, fainter: a pomo's minutes. */
  detail?: string;
  disabled?: boolean;
  onpick: () => void;
}

export interface OpenMenu {
  /** What the menu is, for screen readers. */
  label: string;
  /** Its top left corner. It moves to stay inside the window. */
  x: number;
  y: number;
  items: MenuItem[];
}

export const menu = $state({ open: null as OpenMenu | null });

/** Open a menu just under `el`. */
export function menuUnder(el: Element, label: string, items: MenuItem[]) {
  const box = el.getBoundingClientRect();
  menu.open = { label, x: box.left, y: box.bottom + 6, items };
}

/** Open a menu where the pointer is. */
export function menuAt(e: MouseEvent, label: string, items: MenuItem[]) {
  e.preventDefault();
  menu.open = { label, x: e.clientX, y: e.clientY, items };
}
