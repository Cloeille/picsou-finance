import { useRef, useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useGoals, useCreateGoal, useUpdateGoal, useDeleteGoal } from '@/features/goals/hooks'
import { useAccounts } from '@/features/accounts/hooks'
import { useMemberProfile } from '@/features/profile/hooks'
import { GoalForm } from './GoalForm'
import { emptyGoalForm, type GoalFormState } from './goal-form-state'
import { RecurringPlanCard, SavingsGoalCard } from './GoalCards'
import { planSchedule, planStatus, type PlanStatus } from './plan-math'
import { SavingsRateSummary } from './SavingsRateSummary'
import { parseGoalEditParam, parseRecurringGoalPrefill } from '@/pages/analysis/projection-inflow'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { CalendarBlank, PencilSimple, Plus, Target, Trash } from '@phosphor-icons/react'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ErrorState } from '@/components/shared/ErrorState'
import { PageHeader } from '@/components/shared/PageHeader'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError } from '@/lib/errors'
import { parseAmount, toLocalIsoDate } from '@/lib/utils'
import type { GoalProgress } from '@/types/api'

export function GoalsPage() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  const [searchParams, setSearchParams] = useSearchParams()

  const { data: goals, isLoading, isError, refetch } = useGoals()
  const { data: accounts } = useAccounts()
  const { data: profile } = useMemberProfile()
  const createGoal = useCreateGoal()
  const updateGoal = useUpdateGoal()
  const deleteGoal = useDeleteGoal()

  const [showForm, setShowForm] = useState(() => parseRecurringGoalPrefill(searchParams).open)
  const [editingGoal, setEditingGoal] = useState<GoalProgress | null>(null)
  const [deleteId, setDeleteId] = useState<number | null>(null)
  const [deleteError, setDeleteError] = useState<string | null>(null)
  const [formError, setFormError] = useState<string | null>(null)
  const formSessionRef = useRef(0)
  const [form, setForm] = useState<GoalFormState>(() => {
    const prefill = parseRecurringGoalPrefill(searchParams)
    if (!prefill.open) return emptyGoalForm
    return {
      ...emptyGoalForm,
      type: 'RECURRING_INVESTMENT',
      monthlyAmount: prefill.monthlyAmount,
      accountIds: prefill.accountIds,
    }
  })
  // `?edit=<id>`, from the projection or goal detail page: open that goal's form once loaded.
  const [pendingEditId, setPendingEditId] = useState(() => parseGoalEditParam(searchParams))
  // Captured once from navigation state when entering via `?edit=<id>`, cleared on any manual open
  // or when the target goal is missing so stale navigation state never hijacks later forms.
  const [editReturn, setEditReturn] = useState<{ to: string; state: unknown } | null>(() => {
    if (parseGoalEditParam(searchParams) == null) return null
    const navState = location.state as { returnTo?: unknown; returnState?: unknown } | null
    if (
      typeof navState?.returnTo === 'string' &&
      /^\/goals\/\d+(?:\/calendar)?(?:\?tab=(?:overview|calendar))?$/.test(navState.returnTo)
    ) {
      return { to: navState.returnTo, state: navState.returnState }
    }
    return null
  })
  // Lazy initializer, not a bare `new Date()` in render: the React Compiler's `purity` rule
  // forbids reading the clock while rendering, and a date that changed every render would
  // re-evaluate which plans are running on every keystroke.
  const [today] = useState(() => toLocalIsoDate())

  // Only keep account IDs present in the loaded accounts list so an invalid or non-owned
  // `accountId` query param never triggers a 404 holdings request or enables a doomed submit.
  const loadedAccountIds = accounts ? new Set(accounts.map((a) => a.id)) : null
  const validAccountIds = loadedAccountIds
    ? form.accountIds.filter((id) => loadedAccountIds.has(id))
    : []

  const openCreate = () => {
    formSessionRef.current += 1
    setEditReturn(null)
    setEditingGoal(null)
    setFormError(null)
    setForm(emptyGoalForm)
    setShowForm(true)
  }

  const openEdit = (goal: GoalProgress, preserveReturn = false) => {
    if (!preserveReturn) setEditReturn(null)
    setEditingGoal(goal)
    setFormError(null)
    setForm({
      name: goal.name,
      type: goal.type,
      targetAmount: goal.targetAmount == null ? '' : String(goal.targetAmount),
      deadline: goal.deadline ?? '',
      monthlyAmount: goal.monthlyAmount == null ? '' : String(goal.monthlyAmount),
      expectedReturn: goal.expectedReturn == null ? '' : String(goal.expectedReturn),
      startDate: goal.startDate ?? '',
      endDate: goal.endDate ?? '',
      allocations: goal.allocations.map((a) => ({ ticker: a.ticker, amount: String(a.monthlyAmount) })),
      accountIds: goal.accounts.map((a) => a.id),
    })
    setShowForm(true)
  }

  if (pendingEditId != null && goals) {
    setPendingEditId(null)
    const target = goals.find((g) => g.id === pendingEditId)
    if (target) {
      openEdit(target, true)
    } else {
      setEditReturn(null)
    }
  }

  const closeForm = () => {
    formSessionRef.current += 1
    const returnTarget = editReturn
    setEditReturn(null)
    setShowForm(false)
    setEditingGoal(null)
    setFormError(null)
    if (returnTarget) {
      navigate(returnTarget.to, { replace: true, state: returnTarget.state })
      return
    }
    const linkParams = ['create', 'amount', 'accountId', 'edit']
    if (linkParams.some((key) => searchParams.has(key))) {
      const next = new URLSearchParams(searchParams)
      for (const key of linkParams) next.delete(key)
      setSearchParams(next, { replace: true })
    }
  }

  // The form has checked every field before calling this; the backend stays the authority.
  const handleSubmit = async () => {
    // The two shapes send different halves; the backend defaults an omitted type, but being
    // explicit here keeps the payload readable in the network tab.
    const recurring = form.type === 'RECURRING_INVESTMENT'
    const data = {
      name: form.name,
      type: form.type,
      targetAmount: recurring ? null : parseAmount(form.targetAmount),
      deadline: recurring ? null : form.deadline,
      monthlyAmount: recurring ? parseAmount(form.monthlyAmount) : null,
      expectedReturn: recurring && form.expectedReturn ? parseAmount(form.expectedReturn) : null,
      startDate: recurring && form.startDate ? form.startDate : null,
      endDate: recurring && form.endDate ? form.endDate : null,
      allocations: recurring
        ? form.allocations
            .map((a) => ({ ticker: a.ticker, monthlyAmount: parseAmount(a.amount) }))
            // A ticked line with an empty amount is a line the user has not finished; sending
            // NaN would be a 422 on a field they cannot see.
            .filter((a) => Number.isFinite(a.monthlyAmount) && a.monthlyAmount > 0)
        : [],
      accountIds: validAccountIds,
    }
    const session = ++formSessionRef.current
    setFormError(null)
    try {
      if (editingGoal) {
        await updateGoal.mutateAsync({ id: editingGoal.id, data })
      } else {
        await createGoal.mutateAsync(data)
      }
      if (formSessionRef.current !== session) return
      closeForm()
    } catch (err) {
      if (formSessionRef.current !== session) return
      setFormError(formatApiError(err, t))
    }
  }

  const toggleAccount = (id: number) => {
    setForm((f) => {
      const current = loadedAccountIds
        ? f.accountIds.filter((a) => loadedAccountIds.has(a))
        : []
      // A recurring plan funds exactly one account — the backend refuses more, so the picker
      // behaves like a radio group rather than letting the user build an invalid request.
      if (f.type === 'RECURRING_INVESTMENT') {
        // The split names positions of the funded account, so changing that account invalidates
        // every line: keeping them would post tickers the new account does not hold, and the
        // backend answers 400.
        return { ...f, accountIds: current.includes(id) ? [] : [id], allocations: [] }
      }
      return {
        ...f,
        accountIds: current.includes(id)
          ? current.filter((a) => a !== id)
          : [...current, id],
      }
    })
  }

  const handleConfirmDelete = async () => {
    if (deleteId == null) return
    setDeleteError(null)
    try {
      await deleteGoal.mutateAsync(deleteId)
      setDeleteId(null)
    } catch (err) {
      setDeleteError(formatApiError(err, t))
    }
  }

  const goalMenu = (goal: GoalProgress, withCalendar: boolean): DropdownMenuOption[] => [
    ...(withCalendar
      ? [{
          label: t('goals.viewCalendar'),
          icon: <Icon icon={CalendarBlank} />,
          onClick: () => navigate(`/goals/${goal.id}/calendar`, { state: buildBackState(location) }),
        }]
      : []),
    { label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => openEdit(goal) },
    { type: 'divider' as const },
    {
      label: t('common.delete'),
      icon: <Icon icon={Trash} />,
      variant: 'destructive' as const,
      onClick: () => {
        setDeleteError(null)
        setDeleteId(goal.id)
      },
    },
  ]
  const menuFor = (goal: GoalProgress, withCalendar: boolean) => (
    // Named after its goal: a screen reader lists every card's menu, and four "Actions" are one too many.
    <MoreMenu label={t('common.actionsFor', { name: goal.name })} size="sm" items={goalMenu(goal, withCalendar)} alignment="end" presentation="adaptive" />
  )

  const header = (
    <PageHeader
      title={t('goals.title')}
      actions={<Button label={t('goals.addGoal')} variant="primary" icon={<Icon icon={Plus} />} onClick={openCreate} />}
    />
  )

  if (isError) {
    return (
      <div className="flex flex-col space-y-6">
        {header}
        <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
      </div>
    )
  }

  if (isLoading) {
    return (
      <div className="@container flex flex-col space-y-6" aria-busy="true">
        {header}
        <div className="grid gap-4 @2xl:grid-cols-2">
          <Skeleton height={200} index={0} />
          <Skeleton height={200} index={1} />
        </div>
      </div>
    )
  }

  const goalList = goals ?? []
  // Two shapes, two sections: a savings target has a percentage and a deadline, a recurring plan
  // has neither, and one list would have to render an empty progress bar for half its rows.
  const savingsTargets = goalList.filter((g) => g.type !== 'RECURRING_INVESTMENT')
  // Running plans first: an ended one stays on the page as a record, below what is paying in.
  const statusOrder: Record<PlanStatus, number> = { active: 0, upcoming: 1, ended: 2 }
  const recurringPlans = goalList
    .filter((g) => g.type === 'RECURRING_INVESTMENT')
    .map((goal) => ({ goal, status: planStatus(goal, today) }))
    .sort((a, b) => statusOrder[a.status] - statusOrder[b.status])

  return (
    // A container, so the cards go two by two from the page's own width, not the window's: the
    // sidebar takes a third of a laptop screen.
    <div className="@container flex flex-col space-y-6">
      {header}

      {goalList.length === 0 ? (
        <Card padding={5}>
          <EmptyState icon={<Icon icon={Target} />} title={t('goals.noGoals')} />
        </Card>
      ) : (
        <div className="flex flex-col gap-8">
          {savingsTargets.length > 0 && (
            <section className="flex flex-col gap-3" aria-labelledby="goals-savings">
              <Heading level={2} id="goals-savings">{t('goals.sections.savings')}</Heading>
              {/* Two columns once each card keeps its sentence to two or three lines. */}
              <ul className="grid gap-4 @2xl:grid-cols-2">
                {savingsTargets.map((goal) => (
                  <li key={goal.id}>
                    <SavingsGoalCard
                      goal={goal}
                      today={today}
                      detailTo={`/goals/${goal.id}`}
                      detailState={buildBackState(location)}
                      menu={menuFor(goal, true)}
                    />
                  </li>
                ))}
              </ul>
            </section>
          )}

          {recurringPlans.length > 0 && (
            <section className="flex flex-col gap-3" aria-labelledby="goals-recurring">
              <div className="flex flex-col gap-1">
                <Heading level={2} id="goals-recurring">{t('goals.sections.recurring')}</Heading>
                <SavingsRateSummary
                  plans={recurringPlans.map(({ goal }) => goal)}
                  monthlyNetIncome={profile?.monthlyNetIncome ?? null}
                  today={today}
                  onOpenSettings={() => navigate('/settings?tab=profile')}
                />
              </div>
              <ul className="grid items-start gap-4 @2xl:grid-cols-2">
                {recurringPlans.map(({ goal, status }) => (
                  <li key={goal.id}>
                    <RecurringPlanCard
                      goal={goal}
                      status={status}
                      schedule={planSchedule(goal, today)}
                      menu={menuFor(goal, false)}
                    />
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
      )}

      <Dialog isOpen={showForm} onOpenChange={(open) => { if (!open) closeForm() }} width={600} padding={6} purpose="form">
        {/* Mounted while open: each opening starts with no error shown. */}
        {showForm && (
          <GoalForm
            editing={editingGoal != null}
            form={form}
            setForm={setForm}
            accounts={accounts}
            selectedAccountIds={validAccountIds}
            onToggleAccount={toggleAccount}
            today={today}
            saving={createGoal.isPending || updateGoal.isPending}
            error={formError}
            onSubmit={handleSubmit}
            onClose={closeForm}
          />
        )}
      </Dialog>

      {/* Delete confirm dialog */}
      <ConfirmDialog
        open={deleteId != null}
        onOpenChange={(open) => {
          if (!open) {
            setDeleteId(null)
            setDeleteError(null)
          }
        }}
        title={t('goals.deleteGoal')}
        description={t('goals.deleteGoalConfirm', {
          name: goals?.find((g) => g.id === deleteId)?.name ?? '',
        })}
        error={deleteError ?? undefined}
        onConfirm={handleConfirmDelete}
        loading={deleteGoal.isPending}
        variant="destructive"
      />
    </div>
  )
}
