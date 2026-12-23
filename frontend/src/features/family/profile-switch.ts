import { matchQuery, type Mutation, type Query, type QueryClient, type QueryKey } from '@tanstack/react-query'
import i18n from 'i18next'
import { toast } from 'sonner'
import { SESSION_PROBE_KEY } from '@/lib/constants'

/** The only reads kept: they do not depend on the profile shown, and something stands on each. */
const PROFILE_FREE = [
  // The route guards show a spinner instead of the app while either loads.
  SESSION_PROBE_KEY,
  ['setup', 'status'],
  // Error reporting stops while this one is unread.
  ['telemetry', 'config'],
  // The switcher itself, with the name of the profile shown.
  ['family', 'members'],
] as const satisfies readonly QueryKey[]

const isProfileFree = (query: Query) => PROFILE_FREE.some((queryKey) => matchQuery({ queryKey }, query))

/** `meta` of the mutations that do not depend on the profile shown: a switch leaves them alone. */
export const ANY_PROFILE = { anyProfile: true } as const

const followed = new WeakSet<Mutation>()

const LOST = 'profile-switch'

/** The notices on screen, except the one that says an action was lost: it stands for any member. */
const notices = () => toast.getToasts().map(({ id }) => id).filter((id) => id !== LOST)

/**
 * What was sent for the previous profile goes on for it, but its page is gone. Its notices are
 * closed as they come, since their Undo would write for the next member, and one message says what
 * failed. What is still held back without a network has not left: it would leave for the member
 * shown by then, so it is given up.
 */
function followActionsOfPreviousProfile(queryClient: QueryClient) {
  const failed = () => toast.error(i18n.t('family.actionLostOnSwitch'), { id: LOST })
  const mutations = queryClient.getMutationCache()
  const depends = (mutation: Mutation) => mutation.meta?.anyProfile !== true
  for (const mutation of mutations.findAll({ status: 'pending', predicate: depends })) {
    if (mutation.state.isPaused) {
      mutations.remove(mutation)
      failed()
      continue
    }
    if (followed.has(mutation)) continue
    followed.add(mutation)
    const stop = mutations.subscribe((event) => {
      if (event.mutation !== mutation) return
      if (event.type === 'removed') stop()
      if (mutation.state.status === 'pending') return
      stop()
      // Its own page may still raise a notice right after this: that one only is closed.
      const others = new Set(notices())
      setTimeout(() => {
        for (const id of notices()) if (!others.has(id)) toast.dismiss(id)
        if (mutation.state.status === 'error') failed()
      })
    })
  }
}

/**
 * To call once the profile shown has changed. Query keys do not name the member, so what was read
 * for the previous one is dropped, not only marked stale: until the next answer, or when it fails,
 * a page would show it under the new member's name, or save it there. So are the answers still on
 * their way. A new query is covered without being listed here.
 */
export function readAsNewProfile(queryClient: QueryClient) {
  // Cancels the reads in flight too: an invalidation leaves a first read running, and those of the
  // pages left before.
  void queryClient.resetQueries({ predicate: (query) => !isProfileFree(query) })
  void queryClient.invalidateQueries({ predicate: isProfileFree })
  // An "Undo" still on screen would write the previous member's data for the new one.
  for (const id of notices()) toast.dismiss(id)
  followActionsOfPreviousProfile(queryClient)
}
