/**
 * Whether a key sent to this page's address would cross the network unencrypted: plain HTTP to any
 * host but this computer. Browsers count `localhost`, its subdomains and the loopback addresses as
 * secure, and a key sent there never leaves the machine.
 */
export function isPlainHttpRemote(location: Pick<Location, 'protocol' | 'hostname'>): boolean {
  if (location.protocol !== 'http:') return false
  const host = location.hostname
  return !(host === 'localhost' || host.endsWith('.localhost') || host === '127.0.0.1' || host === '[::1]')
}
