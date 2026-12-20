/**
 * Squarified treemap layout (Bruls, Huizing and van Wijk): proportional rectangles in a 0–100
 * coordinate space, as close to squares as the values allow.
 *
 * Generic over anything carrying a value. Written for the dashboard's former account treemap,
 * it now lays out the diversification breakdown.
 *
 * Percentage units rather than pixels: the caller positions absolutely, and only the box's
 * shape (`aspect`, its width over its height) enters the layout, not its size.
 */
export interface TreemapRect<T> {
  x: number
  y: number
  w: number
  h: number
  item: T
}

interface Cell<T> {
  item: T
  area: number
}

/**
 * The longest side over the shortest of the most elongated tile a row of `areas` makes when laid
 * along a side of length `side`: the number the layout keeps low.
 */
function worstRatio(areas: number[], side: number): number {
  const sum = areas.reduce((s, a) => s + a, 0)
  const max = Math.max(...areas)
  const min = Math.min(...areas)
  const side2 = side * side
  return Math.max((side2 * max) / (sum * sum), (sum * sum) / (side2 * min))
}

/**
 * Lays items out largest-first in a box `aspect` times wider than it is tall.
 *
 * Each row runs along the box's shorter side and takes items while that makes its worst tile
 * squarer; then the row is set down and the rest fill what is left. The former slice-and-dice
 * split a square in alternate directions whatever the box's shape: drawn 2.5 times wider than
 * tall, its last items became 4px slivers along the edges.
 *
 * Items worth nothing take no tile.
 */
export function squarify<T>(items: T[], valueOf: (item: T) => number, aspect = 1): TreemapRect<T>[] {
  const sorted = [...items].filter((i) => valueOf(i) > 0).sort((a, b) => valueOf(b) - valueOf(a))
  const total = sorted.reduce((s, i) => s + valueOf(i), 0)
  if (sorted.length === 0 || total <= 0 || !(aspect > 0)) return []

  // Laid out in a box of the real shape, 100 tall, then its x and widths are brought back to 0–100.
  let x = 0
  let y = 0
  let w = 100 * aspect
  let h = 100
  const cells: Cell<T>[] = sorted.map((item) => ({ item, area: (valueOf(item) / total) * w * h }))
  const placed: TreemapRect<T>[] = []

  const setDown = (row: Cell<T>[]) => {
    const sum = row.reduce((s, c) => s + c.area, 0)
    if (w >= h) {
      // A column at the left, as tall as the box.
      const colW = sum / h
      let cy = y
      for (const cell of row) {
        const ch = cell.area / colW
        placed.push({ x, y: cy, w: colW, h: ch, item: cell.item })
        cy += ch
      }
      x += colW
      w -= colW
    } else {
      // A row at the top, as wide as the box.
      const rowH = sum / w
      let cx = x
      for (const cell of row) {
        const cw = cell.area / rowH
        placed.push({ x: cx, y, w: cw, h: rowH, item: cell.item })
        cx += cw
      }
      y += rowH
      h -= rowH
    }
  }

  let row: Cell<T>[] = []
  for (const cell of cells) {
    const side = Math.min(w, h)
    const areas = row.map((c) => c.area)
    if (row.length === 0 || worstRatio([...areas, cell.area], side) <= worstRatio(areas, side)) {
      row.push(cell)
    } else {
      setDown(row)
      row = [cell]
    }
  }
  setDown(row)

  return placed.map((r) => ({ ...r, x: r.x / aspect, w: r.w / aspect }))
}
