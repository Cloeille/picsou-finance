import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { PlusCircle, X } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { extractErrorMessage } from '@/lib/errors'
import { useUpdateSyncSchedule } from '@/features/admin/hooks'
import type { AdminSyncScheduleSettings } from '@/features/admin/api'

const MAX_TIMES = 4
const TIME_RE = /^([01]\d|2[0-3]):[0-5]\d$/
const SUGGESTED_TIMES = ['08:00', '12:00', '18:00', '22:00']

const canonical = (times: string[]) => [...times].sort().join(',')

export function SyncScheduleSection({ settings }: { settings: AdminSyncScheduleSettings }) {
  const { t } = useTranslation()
  const update = useUpdateSyncSchedule()
  const [times, setTimes] = useState(settings.times)

  const invalid = times.some(time => !TIME_RE.test(time)) || new Set(times).size !== times.length
  const dirty = canonical(times) !== canonical(settings.times)

  function addTime() {
    setTimes(prev => [...prev, SUGGESTED_TIMES.find(time => !prev.includes(time)) ?? '12:00'])
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault()
    update.mutate(times, { onSuccess: () => toast.success(t('admin.syncSchedule.saved')) })
  }

  return (
    <Card className="rounded-xl bg-card">
      <CardHeader>
        <CardTitle className="text-base font-semibold">{t('admin.syncSchedule.title')}</CardTitle>
        <CardDescription>
          {t('admin.syncSchedule.description', { timezone: settings.timezone })}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={onSubmit} className="space-y-4" noValidate>
          <div className="flex flex-wrap items-center gap-2">
            {times.map((time, index) => (
              <div key={index} className="flex items-center gap-1">
                <Input
                  type="time"
                  step={60}
                  value={time}
                  onChange={e =>
                    setTimes(prev => prev.map((item, i) => (i === index ? e.target.value : item)))
                  }
                  aria-label={t('admin.syncSchedule.timeLabel', { index: index + 1 })}
                  aria-invalid={invalid}
                  className="w-36"
                />
                {times.length > 1 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    onClick={() => setTimes(prev => prev.filter((_, i) => i !== index))}
                    aria-label={t('admin.syncSchedule.removeTime')}
                  >
                    <X className="size-4" />
                  </Button>
                )}
              </div>
            ))}
            {times.length < MAX_TIMES && (
              <Button type="button" variant="outline" size="sm" onClick={addTime}>
                <PlusCircle className="size-4" />
                {t('admin.syncSchedule.addTime')}
              </Button>
            )}
          </div>

          <p className="text-sm text-muted-foreground">{t('admin.syncSchedule.snapshotsNote')}</p>
          <p className="text-sm text-muted-foreground">{t('admin.syncSchedule.quotaNote')}</p>

          {invalid && (
            <p role="alert" className="text-sm text-destructive">
              {t('admin.syncSchedule.invalid')}
            </p>
          )}
          {update.error && (
            <p role="alert" className="text-sm text-destructive">
              {extractErrorMessage(update.error)}
            </p>
          )}

          <Button type="submit" disabled={update.isPending || !dirty || invalid}>
            {t('common.save')}
          </Button>
        </form>
      </CardContent>
    </Card>
  )
}
