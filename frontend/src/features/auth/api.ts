import { api } from '@/lib/api-client'

export const authApi = {
  changeUsername: (newUsername: string) => api.patch('/auth/username', { newUsername }),
  login: (username: string, password: string) =>
    api.post<{ username: string; role: string; memberId: number; displayName: string }>('/auth/login', { username, password }).then(r => ({
      ...r.data,
      role: r.data.role as 'ADMIN' | 'MEMBER'
    })),
  // A 204 has an empty body; a 200 may carry the IdP end-session URL.
  logout: () =>
    api.post('/auth/logout').then(r => (r.data && typeof r.data === 'object' ? (r.data as { endSessionUrl?: string }) : {})),
  refresh: (config?: { skipGlobalErrorRedirect?: boolean }) =>
    api
      .post<{ username: string; role: string; memberId: number; displayName: string }>(
        '/auth/refresh',
        undefined,
        config,
      )
      .then(r => ({
        ...r.data,
        role: r.data.role as 'ADMIN' | 'MEMBER',
      })),
  desktopAutologin: () =>
    api.post<{ username: string; role: string; memberId: number; displayName: string }>('/auth/desktop-autologin').then(r => ({
      ...r.data,
      role: r.data.role as 'ADMIN' | 'MEMBER'
    })),
  activate: (token: string, password: string, acknowledgedWarning: boolean) =>
    api.post(`/auth/activate/${token}`, { password, acknowledgedWarning }),
}
