import { LATEST_WHATS_NEW } from './whats-new-latest'
import { WHATS_NEW_ARCHIVE } from './whats-new-archive'
import type { WhatsNewRelease } from './whats-new-latest'

export {
  LATEST_WHATS_NEW,
  PICSOU_GITHUB_URL,
  PICSOU_RELEASES_URL,
  PICSOU_UPDATE_COMMAND,
  getLatestWhatsNew,
  releaseNotesUrl,
  resolveWhatsNewLocale,
  type WhatsNewLocale,
  type WhatsNewRelease,
} from './whats-new-latest'

/**
 * Full release history displayed in the lazy-loaded changelog modal (`WhatsNewDialog`).
 *
 * When cutting a new release:
 * 1. Move the current `LATEST_WHATS_NEW` object from `whats-new-latest.ts` to the top of
 *    `WHATS_NEW_ARCHIVE` in `whats-new-archive.ts`.
 * 2. Replace `LATEST_WHATS_NEW` in `whats-new-latest.ts` with the new release.
 */
export const WHATS_NEW_RELEASES: readonly WhatsNewRelease[] = [
  LATEST_WHATS_NEW,
  ...WHATS_NEW_ARCHIVE,
]
