import type { GoalType } from '@/types/api'

export interface GoalFormState {
  name: string
  type: GoalType
  targetAmount: string
  deadline: string
  monthlyAmount: string
  expectedReturn: string
  startDate: string
  endDate: string
  // Amounts stay strings while the user types, like every other field here; parseAmount runs
  // once at submit.
  allocations: { ticker: string; amount: string }[]
  accountIds: number[]
}

export const emptyGoalForm: GoalFormState = {
  name: '',
  type: 'SAVINGS_TARGET',
  targetAmount: '',
  deadline: '',
  monthlyAmount: '',
  expectedReturn: '',
  startDate: '',
  endDate: '',
  allocations: [],
  accountIds: [],
}
