/**
 * The origin a browser sends for an address, or null when it is not one: an http(s) URL, no
 * wildcard. A trailing slash or a path never matches the Origin header, so they are dropped.
 */
export function toOrigin(address: string): string | null {
  const trimmed = address.trim()
  if (trimmed.includes('*')) return null
  try {
    const url = new URL(trimmed)
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.origin : null
  } catch {
    return null
  }
}
