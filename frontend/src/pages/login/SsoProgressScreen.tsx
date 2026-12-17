import { Spinner } from '@astryxdesign/core/Spinner'
import { PublicPage } from '@/components/shared/PublicPage'

/** The wait while the browser goes to the sign-in provider or comes back from it. */
export function SsoProgressScreen({ message }: { message: string }) {
  return (
    <PublicPage>
      <div role="status" className="flex justify-center pt-4 text-center">
        <Spinner size="lg" label={message} />
      </div>
    </PublicPage>
  )
}
