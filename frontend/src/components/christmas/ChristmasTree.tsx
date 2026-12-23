/**
 * The tree at the foot of the menu: it stands flush on whatever comes next in the footer, the
 * release card or, once that is closed, the account row. A window too short for both the
 * destinations and the tree keeps the destinations.
 */
export function ChristmasTree() {
  return (
    <svg
      viewBox="0 0 84 100"
      className="pointer-events-none -mb-2 ml-1 h-26 self-start [@media(max-height:44rem)]:hidden"
      aria-hidden
      data-testid="christmas-tree"
    >
      <path className="picsou-tree-trunk" d="M37 84h10v14H37z" />
      <path className="picsou-tree-low" d="M42 46C50 62 62 76 76 84Q69 90 62 85.500Q53 92 42 87Q31 92 22 85.500Q15 90 8 84C22 76 34 62 42 46Z" />
      <path className="picsou-tree-snow" d="M8 84C14 80.500 19.500 76.500 24 72Q28 75 24.500 78Q24 82 19 81.500Q15 87 8 84ZM76 84C70 80.500 64.500 76.500 60 72Q56 75 59.500 78Q60 82 65 81.500Q69 87 76 84Z" />
      <path className="picsou-tree-mid" d="M42 27C48 40 58 52 68 59Q62 64 57 60.500Q50 66 42 61.500Q34 66 27 60.500Q22 64 16 59C26 52 36 40 42 27Z" />
      <path className="picsou-tree-snow" d="M16 59C21 55.500 25.500 51.500 29 47.500Q33 50.500 29.500 53Q29 57 25 56.500Q22 61.500 16 59ZM68 59C63 55.500 58.500 51.500 55 47.500Q51 50.500 54.500 53Q55 57 59 56.500Q62 61.500 68 59Z" />
      <path className="picsou-tree-top" d="M42 10C46 21 53 31 60 37Q55 41.500 51 38Q46.500 43 42 39Q37.500 43 33 38Q29 41.500 24 37C31 31 38 21 42 10Z" />
      <path className="picsou-tree-snow" d="M24 37C28 33.500 31 30.500 33.500 27Q37 29.500 34 32Q33.500 35.500 30.500 35Q28.500 39 24 37ZM60 37C56 33.500 53 30.500 50.500 27Q47 29.500 50 32Q50.500 35.500 53.500 35Q55.500 39 60 37Z" />
      <g className="picsou-tree-bauble">
        <circle cx="41" cy="31" r="2.600" />
        <circle cx="36" cy="52" r="2.800" />
        <circle cx="49" cy="56" r="2.800" />
        <circle cx="33" cy="79" r="3" />
        <circle cx="44" cy="72" r="3" />
        <circle cx="54" cy="81" r="3" />
        <path d="M42 1L44.600 6.600L50.700 7.300L46.200 11.400L47.400 17.400L42 14.400L36.600 17.400L37.800 11.400L33.300 7.300L39.400 6.600Z" />
      </g>
      <path className="picsou-tree-snow" d="M6 100C12 93 24 96 34 94C46 92 58 96 66 95C72 94.500 76 97 78 100Z" />
    </svg>
  )
}
