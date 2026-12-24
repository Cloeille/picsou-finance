import { describe, expect, it } from 'vitest'
import { isPlainHttpRemote } from './transport'

describe('isPlainHttpRemote', () => {
  it('flags plain HTTP to another machine, where a key would travel unencrypted', () => {
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: '192.168.1.20' })).toBe(true)
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: 'picsou.example.com' })).toBe(true)
  })

  it('leaves HTTPS and this computer alone', () => {
    expect(isPlainHttpRemote({ protocol: 'https:', hostname: 'picsou.example.com' })).toBe(false)
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: 'localhost' })).toBe(false)
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: 'picsou.localhost' })).toBe(false)
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: '127.0.0.1' })).toBe(false)
    expect(isPlainHttpRemote({ protocol: 'http:', hostname: '[::1]' })).toBe(false)
  })
})
