import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowClockwise, ClockCounterClockwise, DownloadSimple, Trash } from '@phosphor-icons/react'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { useEbCallLog, useClearEbCallLog } from '@/features/admin/hooks'
import { formatDate, localeFromLanguage } from '@/lib/utils'
import type { EbCallEntry } from '@/features/admin/api'
import { buildEbCallLogExport, tryPretty } from './ebCallLogExport'

const EB_ORIGIN = 'https://api.enablebanking.com'

function exportTxt(entries: EbCallEntry[]) {
  const blob = new Blob([buildEbCallLogExport(entries)], { type: 'text/plain' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `enable-banking-calls-${Date.now()}.txt`
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}

function CallDetails({ entry }: { entry: EbCallEntry }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-4 pb-4">
      <div className="flex flex-col gap-1.5">
        <Text type="supporting" weight="medium">{t('admin.ebDebug.address')}</Text>
        <Text type="supporting" className="[overflow-wrap:anywhere]">{entry.url}</Text>
      </div>
      {entry.requestBody && (
        <div className="flex flex-col gap-1.5">
          <Text type="supporting" weight="medium">{t('admin.ebDebug.requestBody')}</Text>
          <CodeBlock code={tryPretty(entry.requestBody)} hasLanguageLabel={false} isWrapped size="sm" width="100%" maxHeight={240} />
        </div>
      )}
      <div className="flex flex-col gap-1.5">
        <Text type="supporting" weight="medium">{t('admin.ebDebug.responseBody')}</Text>
        <CodeBlock code={tryPretty(entry.responseBody)} hasLanguageLabel={false} isWrapped size="sm" width="100%" maxHeight={384} />
      </div>
    </div>
  )
}

/**
 * One exchange: what was asked, when, and the bank's status code. Opening it shows the whole
 * address and the bodies, mounted only while open since an answer can weigh hundreds of
 * kilobytes and the log keeps up to two hundred of them.
 */
function CallRow({
  entry,
  isOpen,
  onOpenChange,
  locale,
}: {
  entry: EbCallEntry
  isOpen: boolean
  onOpenChange: (open: boolean) => void
  locale: string
}) {
  const ok = entry.responseStatus >= 200 && entry.responseStatus < 300
  // The calls of one sync land within seconds of each other: the time keeps its seconds.
  const when = `${formatDate(entry.timestamp, locale)} ${new Date(entry.timestamp).toLocaleTimeString(locale)}`
  return (
    <li className="border-b border-border last:border-b-0">
      <Collapsible
        isOpen={isOpen}
        onOpenChange={onOpenChange}
        trigger={
          // As in the categorisation log: the status shares the first line, a long path wraps
          // instead of truncating (which would push Collapsible's chevron out of line), and the
          // right padding keeps the status off that chevron.
          <span className="flex min-w-0 flex-col gap-0.5 py-1 pr-2">
            <span className="flex items-start justify-between gap-3">
              <Text weight="medium" className="min-w-0 [overflow-wrap:anywhere]">
                {`${entry.method} ${entry.url.replace(EB_ORIGIN, '')}`}
              </Text>
              <Badge variant={ok ? 'success' : 'error'} label={String(entry.responseStatus)} className="mt-0.5 shrink-0" />
            </span>
            <Text type="supporting" color="secondary">{when}</Text>
          </span>
        }
      >
        {isOpen ? <CallDetails entry={entry} /> : null}
      </Collapsible>
    </li>
  )
}

function CallLogPanel({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [expandedIdx, setExpandedIdx] = useState<number | null>(null)
  const { data, isLoading, isFetching, isError, refetch } = useEbCallLog(isOpen)
  const clear = useClearEbCallLog()
  const hasCalls = !!data && data.length > 0

  return (
    <DetailPanel
      isOpen={isOpen}
      onClose={onClose}
      title={t('admin.ebDebug.title')}
      subtitle={hasCalls ? t('admin.ebDebug.callCount', { count: data.length }) : undefined}
      width={640}
      // Full height for a list, so its header and actions stay pinned; an empty log hugs its text.
      phoneHeight={hasCalls ? 'tall' : 'hug'}
      footer={
        // In the footer, so they stay at hand below a long list. Clearing sits apart on the left:
        // the log lives in memory only, so what it drops cannot come back.
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Button
            variant="secondary"
            size="sm"
            icon={<Icon icon={Trash} />}
            label={t('admin.ebDebug.clear')}
            isLoading={clear.isPending}
            isDisabled={!hasCalls}
            onClick={() => clear.mutate(undefined, { onSuccess: () => setExpandedIdx(null) })}
          />
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              size="sm"
              icon={<Icon icon={ArrowClockwise} />}
              label={t('admin.ebDebug.refresh')}
              // A word less, so the three actions keep one line on a phone.
              isIconOnly
              isLoading={isFetching && !isLoading}
              onClick={() => void refetch()}
            />
            <Button
              variant="secondary"
              size="sm"
              icon={<Icon icon={DownloadSimple} />}
              label={t('admin.ebDebug.export')}
              isDisabled={!hasCalls}
              onClick={() => data && exportTxt(data)}
            />
          </div>
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        {/* Before any call: what follows, and the export, hold the bank's data as it was sent. */}
        <Banner status="warning" title={t('admin.ebDebug.rawDataTitle')} description={t('admin.ebDebug.rawDataWarning')} role="note" />
        {isLoading ? (
          <div className="flex flex-col gap-3" aria-busy="true">
            {[0, 1, 2, 3].map((i) => <Skeleton key={i} height={48} index={i} />)}
          </div>
        ) : isError ? (
          <Banner status="error" title={t('admin.ebDebug.loadError')} role="alert" />
        ) : !hasCalls ? (
          <Text color="secondary">{t('admin.ebDebug.empty')}</Text>
        ) : (
          <ul className="flex flex-col">
            {data.map((entry, idx) => (
              <CallRow
                // The log has no id: a call is its time and its place, newest first.
                key={`${entry.timestamp}-${idx}`}
                entry={entry}
                locale={locale}
                isOpen={expandedIdx === idx}
                onOpenChange={(open) => setExpandedIdx(open ? idx : null)}
              />
            ))}
          </ul>
        )}
      </div>
    </DetailPanel>
  )
}

/**
 * Settings → Diagnostics, advanced mode: the raw exchanges with Enable Banking, kept in memory by
 * the server, read in a side panel (a sheet on a phone) and exported as text for a bug report.
 */
export function EnableBankingDebugSection() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)

  return (
    <>
      <Card padding={5}>
        <CardHeader
          title={t('admin.ebDebug.title')}
          help={t('admin.ebDebug.description')}
          actions={
            <Button
              variant="secondary"
              size="sm"
              icon={<Icon icon={ClockCounterClockwise} />}
              label={t('admin.ebDebug.view')}
              onClick={() => setOpen(true)}
            />
          }
        />
      </Card>
      <CallLogPanel isOpen={open} onClose={() => setOpen(false)} />
    </>
  )
}
