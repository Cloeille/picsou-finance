import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ClockCounterClockwise } from '@phosphor-icons/react'
import { Badge, type BadgeVariant } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Pagination } from '@astryxdesign/core/Pagination'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { useAiCalls } from '@/features/admin/hooks'
import { formatDateTime, formatDecimal, formatNumber, formatPercent, localeFromLanguage } from '@/lib/utils'
import type { AiCallLog } from '@/types/api'

const LIMIT = 50

/**
 * What became of the operation, in words: the server records `OK` with whether the category was
 * set or left as a suggestion, `EMPTY` when the model found none, and `ERROR`. Red is kept for the
 * failure alone; the others stay in the app's one voice.
 */
function callOutcome(call: AiCallLog): { key: string; variant: BadgeVariant } {
  if (call.status === 'ERROR') return { key: 'admin.aiActivity.statusFailed', variant: 'error' }
  if (call.status === 'OK' && call.applied) return { key: 'admin.aiActivity.statusApplied', variant: 'success' }
  if (call.status === 'OK') return { key: 'admin.aiActivity.statusSuggested', variant: 'neutral' }
  return { key: 'admin.aiActivity.statusNone', variant: 'neutral' }
}

function CallDetails({ call, locale }: { call: AiCallLog; locale: string }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-4 pb-4">
      {call.error && <Banner status="error" title={t('admin.aiActivity.statusFailed')} description={call.error} />}
      <MetadataList columns={2}>
        <MetadataListItem label={t('admin.aiActivity.model')}>{call.model || call.provider}</MetadataListItem>
        {call.chosenSlug && (
          <MetadataListItem label={t('admin.aiActivity.category')}>
            {call.confidence != null
              ? t('admin.aiActivity.categoryWithConfidence', {
                  category: call.chosenSlug,
                  confidence: formatPercent(call.confidence * 100, { fractionDigits: 0 }, locale),
                })
              : call.chosenSlug}
          </MetadataListItem>
        )}
        {call.promptTokens != null && (
          <MetadataListItem label={t('admin.aiActivity.tokensSent')}>{formatNumber(call.promptTokens, locale)}</MetadataListItem>
        )}
        {call.completionTokens != null && (
          <MetadataListItem label={t('admin.aiActivity.tokensReceived')}>
            {formatNumber(call.completionTokens, locale)}
          </MetadataListItem>
        )}
        {call.latencyMs != null && (
          <MetadataListItem label={t('admin.aiActivity.duration')}>
            {t('admin.aiActivity.seconds', { value: formatDecimal(call.latencyMs / 1000, 1, locale) })}
          </MetadataListItem>
        )}
      </MetadataList>
      {call.prompt && (
        <div className="flex flex-col gap-1.5">
          <Text type="supporting" weight="medium">{t('admin.aiActivity.request')}</Text>
          <CodeBlock code={call.prompt} hasLanguageLabel={false} isWrapped size="sm" width="100%" maxHeight={240} />
        </div>
      )}
      {call.response && (
        <div className="flex flex-col gap-1.5">
          <Text type="supporting" weight="medium">{t('admin.aiActivity.response')}</Text>
          <CodeBlock code={call.response} hasLanguageLabel={false} isWrapped size="sm" width="100%" maxHeight={240} />
        </div>
      )}
    </div>
  )
}

/**
 * One request: the operation, when it went and what it cost, its outcome; opening it shows the
 * model, the category with its confidence, the time taken and the exchanged texts. The details
 * mount only while open, since a request text can run long and a page holds fifty of them.
 */
function CallRow({
  call,
  isOpen,
  onOpenChange,
  locale,
}: {
  call: AiCallLog
  isOpen: boolean
  onOpenChange: (open: boolean) => void
  locale: string
}) {
  const { t } = useTranslation()
  const outcome = callOutcome(call)
  const when = formatDateTime(call.createdAt, locale)
  const tokens = call.totalTokens != null
    ? t('admin.aiActivity.tokens', { count: call.totalTokens, tokens: formatNumber(call.totalTokens, locale) })
    : null
  return (
    <li className="border-b border-border last:border-b-0">
      <Collapsible
        isOpen={isOpen}
        onOpenChange={onOpenChange}
        trigger={
          // The outcome shares the first line with the operation, so the date and the tokens keep a
          // whole line on a phone. Long labels wrap rather than truncate: a truncated label would
          // keep its full width inside Collapsible's trigger and push the chevron out of line.
          // The right padding keeps the outcome off that chevron.
          <span className="flex min-w-0 flex-col gap-0.5 py-1 pr-2">
            <span className="flex items-start justify-between gap-3">
              <Text weight="medium" className="min-w-0 [overflow-wrap:anywhere]">
                {call.merchantLabel || t('admin.aiActivity.noLabel')}
              </Text>
              <Badge variant={outcome.variant} label={t(outcome.key)} className="mt-0.5 shrink-0" />
            </span>
            {/* The date and the tokens at either end of the line: joined by « · », they read as one run. */}
            <span className="flex flex-wrap items-baseline justify-between gap-x-3">
              <Text type="supporting" color="secondary">{when}</Text>
              {tokens && <Text type="supporting" color="secondary" hasTabularNumbers>{tokens}</Text>}
            </span>
          </span>
        }
      >
        {isOpen ? <CallDetails call={call} locale={locale} /> : null}
      </Collapsible>
    </li>
  )
}

function CallLogPanel({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [offset, setOffset] = useState(0)
  const [expandedId, setExpandedId] = useState<number | null>(null)
  const { data, isLoading, isError } = useAiCalls(LIMIT, offset, isOpen)

  const total = data?.total ?? 0
  const summary =
    total > 0
      ? t('admin.aiActivity.summary', {
          count: total,
          calls: formatNumber(total, locale),
          tokens: formatNumber(data?.totalTokens ?? 0, locale),
        })
      : undefined

  return (
    <DetailPanel
      isOpen={isOpen}
      onClose={onClose}
      title={t('admin.aiActivity.title')}
      subtitle={summary}
      width={640}
      // Full height for a list, so its header and pages stay pinned; an empty log hugs its text.
      phoneHeight={data && data.items.length > 0 ? 'tall' : 'hug'}
      footer={
        total > LIMIT ? (
          <Pagination
            variant="count"
            size="sm"
            page={Math.floor(offset / LIMIT) + 1}
            pageSize={LIMIT}
            totalItems={total}
            onChange={(page) => {
              setOffset((page - 1) * LIMIT)
              setExpandedId(null)
            }}
          />
        ) : undefined
      }
    >
      {isLoading ? (
        <div className="flex flex-col gap-3" aria-busy="true">
          {[0, 1, 2, 3].map((i) => <Skeleton key={i} height={48} index={i} />)}
        </div>
      ) : isError ? (
        <Banner status="error" title={t('admin.aiActivity.loadError')} role="alert" />
      ) : !data || data.items.length === 0 ? (
        <Text color="secondary">{t('admin.aiActivity.empty')}</Text>
      ) : (
        <ul className="flex flex-col">
          {data.items.map((call) => (
            <CallRow
              key={call.id}
              call={call}
              locale={locale}
              isOpen={expandedId === call.id}
              onOpenChange={(open) => setExpandedId(open ? call.id : null)}
            />
          ))}
        </ul>
      )}
    </DetailPanel>
  )
}

/**
 * Administration → AI, advanced mode: the log of what automatic categorisation asked the service,
 * one request per operation, read in a side panel (a sheet on a phone) a page of fifty at a time.
 */
export function AiActivitySection() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Card padding={5}>
        <CardHeader
          title={t('admin.aiActivity.title')}
          hint={t('admin.aiActivity.description')}
          actions={
            <Button
              variant="secondary"
              size="sm"
              icon={<Icon icon={ClockCounterClockwise} />}
              className="picsou-touch-hit"
              label={t('admin.aiActivity.view')}
              onClick={() => setOpen(true)}
            />
          }
        />
      </Card>
      <CallLogPanel isOpen={open} onClose={() => setOpen(false)} />
    </>
  )
}
