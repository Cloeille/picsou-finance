import { create } from 'zustand'

interface UserData {
  username: string
  role: 'ADMIN' | 'MEMBER'
  memberId: number
  displayName: string
}

interface AuthState {
  user: UserData | null
  isAuthenticated: boolean
  login: (data: UserData) => void
  logout: () => void
  setUsername: (username: string) => void
}

const STORAGE_KEY = 'picsou_user'

function isUserData(v: unknown): v is UserData {
  if (!v || typeof v !== 'object') return false
  const u = v as Record<string, unknown>
  return typeof u.username === 'string' && (u.role === 'ADMIN' || u.role === 'MEMBER')
    && typeof u.memberId === 'number' && typeof u.displayName === 'string'
}

function readStoredUser(): UserData | null {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    const parsed: unknown = JSON.parse(raw)
    if (isUserData(parsed)) return parsed
    sessionStorage.removeItem(STORAGE_KEY)
  } catch {
    try { sessionStorage.removeItem(STORAGE_KEY) } catch { /* storage unavailable */ }
  }
  return null
}

const initialUser = readStoredUser()

export const useAuthStore = create<AuthState>((set, get) => ({
  user: initialUser,
  isAuthenticated: initialUser !== null,
  login: (data) => {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(data))
    set({ user: data, isAuthenticated: true })
  },
  logout: () => {
    sessionStorage.removeItem(STORAGE_KEY)
    set({ user: null, isAuthenticated: false })
  },
  setUsername: (username) => {
    const current = get().user
    if (!current) return
    const updated = { ...current, username }
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(updated))
    set({ user: updated })
  },
}))
