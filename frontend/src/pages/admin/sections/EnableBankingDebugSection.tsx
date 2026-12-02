import { Fragment, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { DownloadSimple, Trash } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/sheet'
import { useEbCallLog, useClearEbCallLog } from '@/features/admin/hooks'
import { localeFromLanguage } from '@/lib/utils'
import type { EbCallEntry } from '@/features/admin/api'
import { buildEbCallLogExport, tryPretty } from './ebCallLogExport'

function StatusBadge({ status }: { status: number }) {
  const ok = status >= 200 && status < 300
  return (
    <span
      className={`inline-flex items-center rounded-md px-2 py-0.5 text-xs font-medium tabular-nums ${
        ok
          ? 'bg-emerald-100 text-emerald-700 dark:bg-emerald-900/30 dark:text-emerald-400'
          : 'bg-destructive/10 text-destructive'
      }`}
    >
      {status}
    </span>
  )
}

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

function EbCallLogDialog() {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [expandedIdx, setExpandedIdx] = useState<number | null>(null)
  const { data, isLoading, isError, refetch } = useEbCallLog(true)
  const clear = useClearEbCallLog()

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4">
      {/* Toolbar */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
        <span className="text-sm text-muted-foreground">
          {data
            ? t('admin.ebDebug.callCount', { count: data.length })
            : !isLoading && !isError
              ? t('admin.ebDebug.noCallsShort')
              : null}
        </span>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" size="sm" onClick={() => refetch()}>
            {t('admin.ebDebug.refresh')}
          </Button>
          {data && data.length > 0 && (
            <Button variant="outline" size="sm" onClick={() => exportTxt(data)}>
              <DownloadSimple className="size-3.5" aria-hidden="true" />
              {t('admin.ebDebug.exportTxt')}
            </Button>
          )}
          <Button
            variant="outline"
            size="sm"
            disabled={clear.isPending || !data?.length}
            onClick={() => { clear.mutate(); setExpandedIdx(null) }}
          >
            <Trash className="size-3.5" aria-hidden="true" />
            {t('admin.ebDebug.clear')}
          </Button>
        </div>
      </div>

      <p role="note" className="text-xs text-foreground">
        {t('admin.ebDebug.rawDataWarning')}
      </p>

      {isLoading && (
        <p className="py-8 text-center text-sm text-muted-foreground animate-pulse">
          {t('common.loading')}
        </p>
      )}
      {isError && (
        <p role="alert" className="text-sm text-destructive">{t('admin.ebDebug.loadError')}</p>
      )}
      {!isLoading && !isError && data?.length === 0 && (
        <p className="py-8 text-center text-sm text-muted-foreground">
          {t('admin.ebDebug.empty')}
        </p>
      )}

      {!isLoading && !isError && data && data.length > 0 && (
        <div className="min-h-0 flex-1 overflow-auto">
          <table className="w-full min-w-[560px] text-sm">
            <thead className="sticky top-0 bg-popover">
                <tr className="border-b text-left text-xs font-medium text-muted-foreground">
                  <th className="pb-2 pr-3 w-[140px]">{t('admin.ebDebug.colTime')}</th>
                  <th className="pb-2 pr-3 w-[70px]">{t('admin.ebDebug.colMethod')}</th>
                  <th className="pb-2 pr-3">{t('admin.ebDebug.colEndpoint')}</th>
                  <th className="pb-2 w-[70px] text-center">{t('admin.ebDebug.colStatus')}</th>
                </tr>
              </thead>
              <tbody>
                {data.map((entry, idx) => (
                  <Fragment key={`${entry.timestamp}-${idx}`}>
                    <tr
                      className="cursor-pointer border-b last:border-0 hover:bg-muted/30"
                      onClick={() => setExpandedIdx(expandedIdx === idx ? null : idx)}
                    >
                      <td className="py-2 pr-3 text-xs text-muted-foreground whitespace-nowrap">
                        <button
                          type="button"
                          aria-expanded={expandedIdx === idx}
                          // The time alone repeats across rows and days: date, method and path tell them apart.
                          aria-label={`${new Date(entry.timestamp).toLocaleString(locale)} · ${entry.method} ${entry.url.replace('https://api.enablebanking.com', '')}`}
                          className="text-left hover:text-foreground"
                          onClick={(e) => {
                            e.stopPropagation()
                            setExpandedIdx(expandedIdx === idx ? null : idx)
                          }}
                        >
                          {new Date(entry.timestamp).toLocaleTimeString(locale)}
                        </button>
                      </td>
                      <td className="py-2 pr-3 text-xs font-mono font-medium">
                        {entry.method}
                      </td>
                      <td className="py-2 pr-3 text-xs font-mono truncate max-w-[320px]">
                        {entry.url.replace('https://api.enablebanking.com', '')}
                      </td>
                      <td className="py-2 text-center">
                        <StatusBadge status={entry.responseStatus} />
                      </td>
                    </tr>
                    {expandedIdx === idx && (
                      <tr className="border-b last:border-0 bg-muted/10">
                        <td colSpan={4} className="px-2 pb-3 pt-1 space-y-3">
                          <p className="text-xs break-all text-muted-foreground">
                            {entry.method} {entry.url}
                          </p>
                          {entry.requestBody && (
                            <div>
                              <p className="mb-1 text-xs font-medium text-muted-foreground">
                                {t('admin.ebDebug.requestBody')}
                              </p>
                              <pre className="whitespace-pre-wrap break-all text-xs max-h-48 overflow-auto rounded-md bg-muted/40 p-2.5">
                                {tryPretty(entry.requestBody)}
                              </pre>
                            </div>
                          )}
                          <div>
                            <p className="mb-1 text-xs font-medium text-muted-foreground">
                              {t('admin.ebDebug.responseBody')}
                            </p>
                            <pre className="whitespace-pre-wrap break-all text-xs max-h-96 overflow-auto rounded-md bg-muted/40 p-2.5">
                              {tryPretty(entry.responseBody)}
                            </pre>
                          </div>
                        </td>
                      </tr>
                    )}
                  </Fragment>
                ))}
              </tbody>
            </table>
        </div>
      )}
    </div>
  )
}

export function EnableBankingDebugSection() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)

  return (
    <Card className="rounded-xl bg-card">
      <CardHeader>
        <CardTitle className="text-base font-semibold">
          {t('admin.ebDebug.title')}
        </CardTitle>
        <CardDescription>
          {t('admin.ebDebug.description')}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <Sheet open={open} onOpenChange={setOpen}>
          <SheetTrigger asChild>
            <Button variant="outline">{t('admin.ebDebug.viewCalls')}</Button>
          </SheetTrigger>
          <SheetContent side="right" size="wide" aria-describedby={undefined} className="overflow-hidden p-0">
            <div className="flex min-h-0 flex-1 flex-col gap-4 p-6">
              <SheetHeader className="shrink-0 p-0 pr-8">
                <SheetTitle>{t('admin.ebDebug.sheetTitle')}</SheetTitle>
              </SheetHeader>
              {open && <EbCallLogDialog />}
            </div>
          </SheetContent>
        </Sheet>
      </CardContent>
    </Card>
  )
}
