# AI categorization without a member switch

- Status: accepted
- Date: 2026-12-01
- Supersedes: the `ai_categorization_enabled` master opt-in of
  [AI transaction categorization](./2026-06-26-ai-transaction-categorization.md)

## Context

AI categorization needed two steps: an administrator configures a provider, then each member
turns on a switch in Budget → Manage. A member who had just configured the provider opened the
**Automate** menu and found no AI action. The switch gated nothing else: the categorization job
never runs on its own, only when the member starts it from that menu or through the MCP tool.

## Decision

The switch is removed. The AI action is offered whenever a provider is configured, which
`GET /api/budget/settings` reports as `aiAvailable`. Starting the job is the opt-in. The mode and
the confidence threshold stay per member, shown in Budget → Manage when a provider exists.

The `budget_settings.ai_categorization_enabled` column stays in both schemas but is no longer read
or written; dropping it would take a migration pair for no behaviour.

## Consequences

- Transaction labels go to the provider only after a member asks, as before.
- A member of a household whose administrator configured a provider can run the job without
  changing a setting first.
- API clients that send `aiCategorizationEnabled` are not rejected: the field is ignored.
