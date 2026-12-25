"""Reads Société Générale's shuffled keypad: a 4x4 image holding the ten digits.

The cells are reduced to a coarse ink grid in the page itself (no imaging library), then
matched against reference grids. A keypad that does not read as exactly the ten digits is
refused: a guessed digit would burn one of the bank's login attempts.
"""

GRID = 4
SIGNATURE_SIDE = 12
MAX_DISTANCE = 12
KEYPAD_SELECTOR = "#img_clavier"

# Runs in the page: one string of SIGNATURE_SIDE**2 bits per cell, "" for a blank cell.
SIGNATURES_JS = """
async ([selector, grid, side]) => {
  const img = document.querySelector(selector);
  await img.decode();
  const canvas = document.createElement('canvas');
  canvas.width = img.naturalWidth; canvas.height = img.naturalHeight;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#fff'; ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(img, 0, 0);
  const w = canvas.width / grid, h = canvas.height / grid, out = [];
  for (let row = 0; row < grid; row++) for (let col = 0; col < grid; col++) {
    // the inner part only, so that the key's border never counts as ink
    const d = ctx.getImageData(col * w + w * 0.2, row * h + h * 0.2, w * 0.6, h * 0.6);
    const ink = [];
    for (let y = 0; y < d.height; y++) for (let x = 0; x < d.width; x++) {
      const i = (y * d.width + x) * 4;
      if (d.data[i] + d.data[i + 1] + d.data[i + 2] < 384) ink.push([x, y]);
    }
    if (!ink.length) { out.push(''); continue; }
    const xs = ink.map(p => p[0]), ys = ink.map(p => p[1]);
    const x0 = Math.min(...xs), y0 = Math.min(...ys);
    const bw = Math.max(...xs) - x0 + 1, bh = Math.max(...ys) - y0 + 1;
    const span = Math.max(bw, bh), cells = new Array(side * side).fill(0);
    for (const [x, y] of ink) {
      const cx = Math.floor((x - x0 + (span - bw) / 2) * side / span);
      const cy = Math.floor((y - y0 + (span - bh) / 2) * side / span);
      cells[cy * side + cx]++;
    }
    const full = (span / side) ** 2;
    out.push(cells.map(n => (n > full * 0.35 ? '1' : '0')).join(''));
  }
  return out;
}
"""


# Taken from one anonymous keypad of the public login page.
REFERENCES: dict[str, str] = {
    "0": (
        "000111111000001110011000001100011100001100001100"
        "001100001100001100001100001100001100001100001100"
        "001100011100001110011000000111111000000011100000"
    ),
    "1": (
        "001111100000000111100000000011100000000011100000"
        "000011100000000011100000000011100000000011100000"
        "000011100000000011100000001111111000001111111000"
    ),
    "2": (
        "001111111000001000111000000000011000000000011000"
        "000000111000000000110000000000110000000001100000"
        "000111100000001110000000001111111100001111111100"
    ),
    "3": (
        "001111111000001000111000000000011000000000011000"
        "000011111000000011100000000000111000000000011100"
        "000000011100001000111100001111111000000111110000"
    ),
    "4": (
        "000011111000000011111000000010111000000010111000"
        "001110111000001100111000011000111000011111111100"
        "011111111100000000111000000000111000000000111000"
    ),
    "5": (
        "001111111000001110000000001100000000001100000000"
        "001111111000001100111000000000011100000000011100"
        "000000011100001000111000001111111000000111100000"
    ),
    "6": (
        "000111111100001110001000001100000000001100000000"
        "001101111000001111111100001100011100001100001100"
        "001100001100001110011100000111111000000011110000"
    ),
    "7": (
        "001111111100000000011000000000110000000000110000"
        "000001100000000001100000000001100000000011100000"
        "000011100000000011000000000011000000000011000000"
    ),
    "8": (
        "001111111000001100011000001100011100001100011000"
        "001111111000000111110000001100111000001100011100"
        "001000001100001100011100001111111000000111110000"
    ),
    "9": (
        "001111111000001100011000001100011100001000001100"
        "001100011100001111111100000111101100000000011100"
        "000000011100001000111000001111110000000111100000"
    ),
}


class KeypadError(Exception):
    """The keypad could not be read with certainty."""


def distance(a: str, b: str) -> int:
    return sum(x != y for x, y in zip(a, b, strict=True))


def read_layout(
    signatures: list[str], references: dict[str, str] = REFERENCES
) -> dict[str, int]:
    """Maps each digit to its cell index (row-major)."""
    if len(signatures) != GRID * GRID:
        raise KeypadError("unexpected keypad size")
    layout: dict[str, int] = {}
    for index, signature in enumerate(signatures):
        if not signature:
            continue
        digit, best = min(
            ((d, distance(signature, ref)) for d, ref in references.items()),
            key=lambda pair: pair[1],
        )
        if best > MAX_DISTANCE or digit in layout:
            raise KeypadError("unrecognised key")
        layout[digit] = index
    if len(layout) != 10:
        raise KeypadError("the keypad does not hold the ten digits")
    return layout
