/** Whether the backend answers its health check, within five seconds. */
export async function answersHealthCheck(): Promise<boolean> {
  try {
    const res = await fetch('/actuator/health', { signal: AbortSignal.timeout(5000) })
    return res.ok
  } catch {
    return false
  }
}
