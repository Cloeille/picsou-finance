import { BudgetPreferencesCard } from './BudgetPreferencesCard'
import { CategoriesCard } from './CategoriesCard'
import { RulesCard } from './RulesCard'

/**
 * The Budget section of the settings: the member's preferences first, then the rules that file
 * operations, then the categories they file into.
 */
export function ManageTab() {
  return (
    <div className="flex flex-col gap-6">
      <BudgetPreferencesCard />
      <RulesCard />
      <CategoriesCard />
    </div>
  )
}
