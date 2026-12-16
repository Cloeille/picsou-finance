import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation } from 'react-router'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PencilSimple, Plus, Trash } from '@phosphor-icons/react'
import { ErrorState } from '@/components/shared/ErrorState'
import { useBudgetSettings, useCreateRule, useDeleteRule, useRules } from '@/features/budget/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { getLocale, localeFromLanguage } from '@/lib/utils'
import type { CategorizationRule } from '@/types/api'
import { CardHeader } from '@/components/shared/CardHeader'
import { readablePattern } from './manage-view'
import { UNDO_TOAST_MS } from './operations'
import { RuleForm } from './RuleForm'

/**
 * The member's categorization rules, in the order the server applies them: each names the text it
 * looks for, how, and the category it files into. `#rules` in the address brings the card into
 * view, which is where the Budget's "Rules" links land.
 */
export function RulesCard() {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n?.resolvedLanguage ?? i18n?.language ?? getLocale())
  const { hash } = useLocation()
  const { data: rules, isLoading, isError, refetch } = useRules()
  const createRule = useCreateRule()
  const deleteRule = useDeleteRule()
  const [form, setForm] = useState<{ open: boolean; editing: CategorizationRule | null }>({ open: false, editing: null })
  const cardRef = useRef<HTMLDivElement>(null)
  // The preferences card above loads at the same time and grows from a short skeleton:
  // scrolling before it settled left the rules most of a screen below the window's top.
  const { isLoading: preferencesLoading } = useBudgetSettings()
  const scrolledToRules = useRef(false)

  useEffect(() => {
    if (hash !== '#rules') {
      scrolledToRules.current = false
      return
    }
    if (scrolledToRules.current || preferencesLoading || isLoading) return
    scrolledToRules.current = true
    cardRef.current?.scrollIntoView({ block: 'start' })
  }, [hash, preferencesLoading, isLoading])

  // Deleting is a gesture easily undone: the rule goes at once, and Undo writes it again with the
  // same priority, which sets its turn among the others. Rows it already filed keep their category.
  const remove = (rule: CategorizationRule) =>
    deleteRule.mutateAsync(rule.id).then(
      () =>
        toast.success(t('budget.rule.deleted', { pattern: readablePattern(rule.pattern, locale) }), {
          duration: UNDO_TOAST_MS,
          action: {
            label: t('common.undo'),
            onClick: () =>
              void createRule
                .mutateAsync({ matchType: rule.matchType, pattern: rule.pattern, categoryId: rule.categoryId, priority: rule.priority })
                .catch((err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))),
          },
        }),
      (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
    )

  const count = rules?.length ?? 0

  return (
    <Card id="rules" ref={cardRef} padding={5} className="scroll-mt-4">
      <CardHeader
        title={t('budget.rule.title')}
        hint={count > 0 ? t('budget.rule.summary', { count }) : t('budget.rule.hint')}
        actions={
          // Secondary: the settings page has no one action above the others.
          <Button
            label={t('budget.rule.add')}
            icon={<Icon icon={Plus} />}
            variant="secondary"
            onClick={() => setForm({ open: true, editing: null })}
          />
        }
      />
      {isLoading && <Skeleton height={120} />}
      {!isLoading && isError && !rules && <ErrorState message={t('budget.rule.error')} onRetry={() => void refetch()} />}
      {rules && count === 0 && <Text color="secondary">{t('budget.rule.empty')}</Text>}
      {rules && count > 0 && (
        <List edge="outset" hasDividers>
          {rules.map((rule) => {
            const text = readablePattern(rule.pattern, locale)
            return (
              <ListItem
                key={rule.id}
                // Nodes, not strings: Astryx cuts a string label or description on one line, and a
                // rule's text or category may be long.
                label={<span className="break-words">{text}</span>}
                description={
                  <span>
                    {t(`budget.rule.match.${rule.matchType.toLowerCase()}`)}
                    {' · '}
                    {rule.categoryName}
                  </span>
                }
                endContent={
                  <MoreMenu
                    label={t('common.actionsFor', { name: text })}
                    items={[
                      { label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => setForm({ open: true, editing: rule }) },
                      { type: 'divider' as const },
                      { label: t('common.delete'), icon: <Icon icon={Trash} />, variant: 'destructive' as const, onClick: () => void remove(rule) },
                    ]}
                    size="sm"
                    alignment="end"
                    presentation="adaptive"
                  />
                }
              />
            )
          })}
        </List>
      )}

      {/* The card owns the dialog: an Astryx dialog draws where it is mounted, and a row's menu
          closes as the dialog opens. */}
      <RuleForm open={form.open} onOpenChange={(open) => setForm((f) => ({ ...f, open }))} editing={form.editing} />
    </Card>
  )
}
