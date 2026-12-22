import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { TimeInput } from '@astryxdesign/core/TimeInput'
import type { ISOTimeString } from '@astryxdesign/core/utils'
import { Plus, X } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { extractErrorMessage } from '@/lib/errors'
import { readableTimeZone } from '@/lib/time-zone'
import { localeFromLanguage } from '@/lib/utils'
import { useUpdateSyncSchedule } from '@/features/admin/hooks'
import type { AdminSyncScheduleSettings } from '@/features/admin/api'

const MAX_TIMES = 4
const TIME_RE = /^([01]\d|2[0-3]):[0-5]\d$/
const SUGGESTED_TIMES = ['08:00', '12:00', '18:00', '22:00']

const canonical = (times: string[]) => [...times].sort().join(',')

/**
 * Settings → Synchronisation, for an administrator: the times of the day the server syncs every
 * bank, written on a 24-hour clock whatever the browser's own habit, in the server's time zone.
 */
export function SyncScheduleSection({ settings }: { settings: AdminSyncScheduleSettings }) {
  const { t, i18n } = useTranslation()
  const update = useUpdateSyncSchedule()
  const [times, setTimes] = useState(settings.times)
  const { city, zone } = readableTimeZone(
    settings.timezone,
    localeFromLanguage(i18n.resolvedLanguage ?? i18n.language),
  )

  const invalid = times.some((time) => !TIME_RE.test(time)) || new Set(times).size !== times.length
  const dirty = canonical(times) !== canonical(settings.times)

  function addTime() {
    setTimes((prev) => [...prev, SUGGESTED_TIMES.find((time) => !prev.includes(time)) ?? '12:00'])
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault()
    // A wrong or repeated time is already said under the times: Save then saves nothing. It is
    // greyed out only while there is nothing to save.
    if (invalid) return
    update.mutate(times, { onSuccess: () => toast.success(t('admin.syncSchedule.saved')) })
  }

  return (
    <Card padding={5}>
      <CardHeader
        title={t('admin.syncSchedule.title')}
        hint={
          city
            ? t('admin.syncSchedule.descriptionCity', { city, zone })
            : t('admin.syncSchedule.descriptionZone', { zone })
        }
      />
      <form onSubmit={onSubmit} className="flex flex-col gap-4" noValidate>
        <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
          {times.map((time, index) => (
            <div key={index} className="flex items-center gap-1">
              <TimeInput
                label={t('admin.syncSchedule.timeLabel', { index: index + 1 })}
                isLabelHidden
                hourFormat="24h"
                // The typed field everywhere: a phone's own picker follows its 12-hour habit.
                presentation="text-input"
                value={(TIME_RE.test(time) ? time : undefined) as ISOTimeString | undefined}
                onChange={(value) =>
                  setTimes((prev) => prev.map((item, i) => (i === index ? (value ?? '') : item)))
                }
                status={invalid && (!TIME_RE.test(time) || times.indexOf(time) !== index) ? { type: 'error' } : undefined}
                width={112}
              />
              {times.length > 1 && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  isIconOnly
                  icon={<Icon icon={X} />}
                  className="picsou-touch-hit"
                  label={t('admin.syncSchedule.removeTime', { index: index + 1 })}
                  onClick={() => setTimes((prev) => prev.filter((_, i) => i !== index))}
                />
              )}
            </div>
          ))}
          {times.length < MAX_TIMES && (
            <Button
              type="button"
              variant="secondary"
              size="sm"
              icon={<Icon icon={Plus} />}
              className="picsou-touch-hit"
              label={t('admin.syncSchedule.addTime')}
              onClick={addTime}
            />
          )}
        </div>

        {invalid && (
          <Text role="alert" type="supporting" color="inherit" className="text-destructive">
            {t('admin.syncSchedule.invalid')}
          </Text>
        )}

        <div className="flex flex-col gap-1">
          <Text type="supporting" color="secondary">{t('admin.syncSchedule.snapshotsNote')}</Text>
          <Text type="supporting" color="secondary">{t('admin.syncSchedule.quotaNote')}</Text>
        </div>

        {update.error && (
          <Banner status="error" title={t('common.error')} description={extractErrorMessage(update.error)} role="alert" />
        )}

        <div className="flex justify-end">
          <Button
            type="submit"
            variant="primary"
            label={t('common.save')}
            isLoading={update.isPending}
            isDisabled={!dirty}
          />
        </div>
      </form>
    </Card>
  )
}
