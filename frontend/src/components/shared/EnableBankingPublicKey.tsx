import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { Check, Copy, DownloadSimple } from '@phosphor-icons/react'

/**
 * The public part of a key Picsou made on the server, to paste into the Enable Banking
 * application: the block itself, a copy button and the file to download. Shared by the first-run
 * wizard and Administration so both say the same thing about the same key.
 */
export function EnableBankingPublicKey({ pem }: { pem: string }) {
  const { t } = useTranslation()
  const [copied, setCopied] = useState(false)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => () => { if (timer.current) clearTimeout(timer.current) }, [])

  async function copy() {
    try {
      await navigator.clipboard.writeText(pem)
      setCopied(true)
      if (timer.current) clearTimeout(timer.current)
      timer.current = setTimeout(() => setCopied(false), 1500)
    } catch {
      // No clipboard over plain HTTP: the block stays on screen to select, or to download.
    }
  }

  function download() {
    const url = URL.createObjectURL(new Blob([pem], { type: 'application/x-pem-file' }))
    const a = document.createElement('a')
    a.href = url
    a.download = 'picsou-enablebanking-public.pem'
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
  }

  return (
    <div className="flex w-full min-w-0 flex-col gap-3">
      <Text type="supporting" color="secondary">{t('admin.enableBanking.key.uploadInstruction')}</Text>
      <CodeBlock
        code={pem}
        hasLanguageLabel={false}
        hasCopyButton={false}
        isWrapped
        size="sm"
        width="100%"
      />
      <div className="flex flex-col gap-2 sm:flex-row">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          icon={<Icon icon={copied ? Check : Copy} />}
          className="picsou-touch-hit"
          label={copied ? t('common.copied') : t('admin.enableBanking.key.copy')}
          onClick={() => void copy()}
        />
        <Button
          type="button"
          variant="secondary"
          size="sm"
          icon={<Icon icon={DownloadSimple} />}
          className="picsou-touch-hit"
          label={t('admin.enableBanking.key.download')}
          onClick={download}
        />
      </div>
    </div>
  )
}
