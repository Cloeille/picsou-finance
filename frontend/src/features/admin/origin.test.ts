import { describe, expect, it } from 'vitest'
import { toOrigin } from './origin'

describe('toOrigin', () => {
  it('keeps the origin a browser sends and refuses what is not one', () => {
    expect(toOrigin(' https://picsou.example.com/ ')).toBe('https://picsou.example.com')
    expect(toOrigin('http://192.168.1.20:8080/app')).toBe('http://192.168.1.20:8080')
    expect(toOrigin('picsou.example.com')).toBeNull()
    expect(toOrigin('https://*.example.com')).toBeNull()
    expect(toOrigin('ftp://files.example.com')).toBeNull()
  })
})
