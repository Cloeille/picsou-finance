import { useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Icon } from '@astryxdesign/core/Icon'
import { Check, Copy, DownloadSimple } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'

/**
 * The last step of a dialog that issued recovery codes, shown once: the codes in clear, two
 * columns from 640 px, with Copy and Download. No close button and no Cancel: the server has
 * already replaced the previous codes, so the member positively says they kept these
 * ({@code onSaved}) before the step goes away.
 */
export function RecoveryCodesView({
  title,
  subtitle,
  codes,
  onSaved,
  saveLabel,
}: {
  title: ReactNode
  subtitle?: ReactNode
  codes: string[]
  onSaved: () => void
  saveLabel: string
}) {
  const { t } = useTranslation()
  const [copied, setCopied] = useState(false)
  const [acknowledged, setAcknowledged] = useState(false)
  // Done is never greyed out: pressed before the box is ticked, it says so under the box.
  const [attempted, setAttempted] = useState(false)

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 2000)
    return () => window.clearTimeout(timer)
  }, [copied])

  const handleCopy = async () => {
    await navigator.clipboard.writeText(codes.join('\n'))
    setCopied(true)
  }

  const handleDownload = () => {
    const blob = new Blob([codes.join('\n') + '\n'], { type: 'text/plain' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = 'picsou-recovery-codes.txt'
    document.body.appendChild(a)
    a.click()
    document.body.removeChild(a)
    URL.revokeObjectURL(url)
  }

  return (
    <DialogLayout
      title={title}
      subtitle={subtitle}
      footer={
        <DialogActions>
          <Button
            label={saveLabel}
            variant="primary"
            onClick={() => (acknowledged ? onSaved() : setAttempted(true))}
            className="picsou-touch-hit"
          />
        </DialogActions>
      }
    >
      {/* Two columns even on a phone: eight digits fit, and the ten codes leave the buttons and
          the checkbox in view instead of below a scroll. */}
      <ul className="grid grid-cols-2 gap-2">
        {codes.map(code => (
          <li key={code}>
            <code className="block rounded-md border border-border bg-muted/40 px-2 py-1.5 text-center font-mono text-sm tracking-wider">
              {code}
            </code>
          </li>
        ))}
      </ul>

      <div className="grid grid-cols-2 gap-2 [&>*]:w-full">
        <Button
          label={copied ? t('settings.mfaCopied') : t('settings.mfaCopy')}
          icon={<Icon icon={copied ? Check : Copy} />}
          variant="secondary"
          size="sm"
          onClick={() => void handleCopy()}
          className="picsou-touch-hit"
        />
        <Button
          label={t('settings.mfaDownload')}
          icon={<Icon icon={DownloadSimple} />}
          variant="secondary"
          size="sm"
          onClick={handleDownload}
          className="picsou-touch-hit"
        />
      </div>

      <CheckboxInput
        label={t('settings.mfaEnrollStep4Confirm')}
        value={acknowledged}
        onChange={setAcknowledged}
        status={attempted && !acknowledged ? { type: 'error', message: t('settings.mfaAcknowledgeMissing') } : undefined}
      />
    </DialogLayout>
  )
}
