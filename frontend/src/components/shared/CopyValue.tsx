import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Icon } from '@astryxdesign/core/Icon'
import { Check, Copy } from '@phosphor-icons/react'

interface CopyValueProps {
  /** What to paste elsewhere: an address, a key, a link. */
  value: string
  /** The button's words, which say what it copies ("Copy the key"). */
  copyLabel: string
}

/**
 * A value to paste elsewhere with a button that copies it. Side by side once the card has room,
 * the button under the value on a phone. The value wraps rather than scrolls, so all of it shows.
 */
export function CopyValue({ value, copyLabel }: CopyValueProps) {
  const { t } = useTranslation()
  const [copied, setCopied] = useState(false)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => () => { if (timer.current) clearTimeout(timer.current) }, [])

  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(true)
      if (timer.current) clearTimeout(timer.current)
      timer.current = setTimeout(() => setCopied(false), 1500)
    } catch {
      // No clipboard over plain HTTP: the value stays on screen to select by hand.
    }
  }

  return (
    <div className="@container min-w-0">
      <div className="flex min-w-0 flex-col gap-2 @[30rem]:flex-row @[30rem]:items-center">
        <div className="min-w-0 flex-1">
          {/* Its own copy icon off: the labelled button beside it says what it copies. */}
          <CodeBlock code={value} hasLanguageLabel={false} hasCopyButton={false} isWrapped size="sm" width="100%" />
        </div>
        <Button
          label={copied ? t('common.copied') : copyLabel}
          icon={<Icon icon={copied ? Check : Copy} />}
          variant="secondary"
          onClick={() => void copy()}
          className="picsou-touch-hit shrink-0"
        />
      </div>
    </div>
  )
}
