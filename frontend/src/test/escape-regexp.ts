/**
 * Escapes text for use inside a RegExp, so a label, a name or a secret matches itself and nothing
 * else. Escaping only the dot, or only the first one, let a bracket, a plus or a backslash in the
 * text change the pattern (CodeQL's js/incomplete-sanitization).
 */
export const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
