import { createBrowserRouter, type RouteObject } from 'react-router'
import { RequireAuth, PublicOnly, RequireAdmin } from '@/features/auth/guards'
import { RequireSetup, SetupOnly } from '@/features/setup/guards'
import { AppLayout } from '@/components/layout/AppLayout'
import { ErrorLayout } from '@/components/layout/ErrorLayout'
import { RouteError } from '@/components/shared/RouteError'
import { RouteSpinner } from '@/components/shared/RouteFallback'
import '@/pages/setup/setup.css'
import { BUDGET_SETTINGS_PATH, TO_REVIEW_PATH } from '@/pages/budget/budget-nav'
import { KeepHashRedirect } from './KeepHashRedirect'
import {
  LoginPage,
  MfaChallengePage,
  SsoCallbackPage,
  SsoCompletePage,
  DashboardPage,
  AccountsPage,
  AccountDetailPage,
  AnalysisPage,
  GoalsPage,
  GoalDetailPage,
  BudgetLayout,
  BudgetOverviewPage,
  CategoryDetailPage,
  SubscriptionsPage,
  EnvelopesPage,
  BudgetTransactionsPage,
  SyncPage,
  SettingsPage,
  ActivationPage,
  FamilyDashboardPage,
  FamilySettingsPage,
  ContributorsPage,
  AdminPage,
  SetupLayout,
  SetupStepIntro,
  SetupStepAdmin,
  SetupStepSecurity,
  SetupStepIntegrations,
  SetupStepComplete,
  SetupStepEnableBanking,
  SetupStepBnp,
  SetupStepBoursoBank,
  SetupStepBourseDirect,
  SetupStepFortuneo,
  SetupStepTradeRepublic,
  SetupStepLbp,
  SetupStepRevolut,
  SetupStepFinary,
  SetupStepCrypto,
  NotFoundPage,
  ForbiddenPage,
  ServerErrorPage,
  ConsentPage,
  SuspensePage,
} from './lazy-pages'

const routes: RouteObject[] = [
  {
    path: '/login',
    element: (
      <RequireSetup>
        <PublicOnly>
          <SuspensePage>
            <LoginPage />
          </SuspensePage>
        </PublicOnly>
      </RequireSetup>
    ),
  },
  {
    // /login/mfa is also for unauthenticated visitors — the user is mid-login
    // (mfa_challenge cookie set, access_token NOT yet set), so PublicOnly applies.
    // No session to restore yet, so skip the probe (a /auth/refresh here would
    // 401 and just flash a skeleton over the challenge form).
    path: '/login/mfa',
    element: (
      <RequireSetup>
        <PublicOnly probe={false}>
          <SuspensePage>
            <MfaChallengePage />
          </SuspensePage>
        </PublicOnly>
      </RequireSetup>
    ),
  },
  {
    // The IdP's redirect target (registered redirect_uri). Outside every guard, like /consent:
    // the page only re-posts the IdP result to the backend SSO chain, signed in or not.
    path: '/login/sso/callback',
    element: (
      <SuspensePage fallback={<RouteSpinner />}>
        <SsoCallbackPage />
      </SuspensePage>
    ),
  },
  {
    // Where the backend lands a successful SSO sign-in. Outside the guards: PublicOnly would
    // redirect a tab that is still flagged as signed in before the page could reset its state.
    path: '/login/sso-complete',
    element: (
      <SuspensePage fallback={<RouteSpinner />}>
        <SsoCompletePage />
      </SuspensePage>
    ),
  },
  {
    // Spring Authorization Server redirects here (`consentPage("/consent")`) when an
    // interactive-consent OAuth2 client (every DCR-registered remote-MCP client) reaches
    // /oauth2/authorize. Deliberately NOT nested under the `/` + RequireAuth tree: the page
    // calls the cookie-authed `/api/oauth2/consent-info` itself and relies on the shared
    // api-client's 401 interceptor to bounce to /login?redirect=/consent?... (preserving
    // client_id/scope/state) when there is no session, exactly like any other API 401 — no
    // separate guard needed here. Also NOT under /oauth2 — nginx routes that prefix straight
    // to the backend, so a `/oauth2/*` SPA route would never be reached.
    path: '/consent',
    element: (
      <SuspensePage>
        <ConsentPage />
      </SuspensePage>
    ),
  },
  {
    path: '/setup',
    element: (
      <SetupOnly>
        <SuspensePage fallback={<RouteSpinner />}>
          <SetupLayout />
        </SuspensePage>
      </SetupOnly>
    ),
    children: [
      { index: true, element: <SuspensePage fallback={null}><SetupStepIntro /></SuspensePage> },
      { path: 'admin', element: <SuspensePage fallback={null}><SetupStepAdmin /></SuspensePage> },
      { path: 'security', element: <SuspensePage fallback={null}><SetupStepSecurity /></SuspensePage> },
      { path: 'integrations', element: <SuspensePage fallback={null}><SetupStepIntegrations /></SuspensePage> },
      { path: 'integrations/enablebanking', element: <SuspensePage fallback={null}><SetupStepEnableBanking /></SuspensePage> },
      { path: 'integrations/bnp', element: <SuspensePage fallback={null}><SetupStepBnp /></SuspensePage> },
      { path: 'integrations/boursobank', element: <SuspensePage fallback={null}><SetupStepBoursoBank /></SuspensePage> },
      { path: 'integrations/boursedirect', element: <SuspensePage fallback={null}><SetupStepBourseDirect /></SuspensePage> },
      { path: 'integrations/fortuneo', element: <SuspensePage fallback={null}><SetupStepFortuneo /></SuspensePage> },
      { path: 'integrations/traderepublic', element: <SuspensePage fallback={null}><SetupStepTradeRepublic /></SuspensePage> },
      { path: 'integrations/lbp', element: <SuspensePage fallback={null}><SetupStepLbp /></SuspensePage> },
      { path: 'integrations/revolut', element: <SuspensePage fallback={null}><SetupStepRevolut /></SuspensePage> },
      { path: 'integrations/finary', element: <SuspensePage fallback={null}><SetupStepFinary /></SuspensePage> },
      { path: 'integrations/crypto', element: <SuspensePage fallback={null}><SetupStepCrypto /></SuspensePage> },
      { path: 'done', element: <SuspensePage fallback={null}><SetupStepComplete /></SuspensePage> },
    ],
  },
  {
    path: '/',
    element: (
      <RequireSetup>
        <RequireAuth>
          <AppLayout />
        </RequireAuth>
      </RequireSetup>
    ),
    children: [
      {
        // Below the shell, so that a crash leaves the member the menu, and telemetry the time to
        // report it: its runtime lives in AppLayout and stops with it.
        errorElement: <RouteError inApp />,
        children: [
          { index: true, element: <SuspensePage><DashboardPage /></SuspensePage> },
          { path: 'accounts', element: <SuspensePage><AccountsPage /></SuspensePage> },
          { path: 'accounts/:id', element: <SuspensePage><AccountDetailPage /></SuspensePage> },
          { path: 'analysis', element: <SuspensePage><AnalysisPage /></SuspensePage> },
          { path: 'goals', element: <SuspensePage><GoalsPage /></SuspensePage> },
          { path: 'goals/:id', element: <SuspensePage><GoalDetailPage /></SuspensePage> },
          { path: 'goals/:id/calendar', element: <SuspensePage><GoalDetailPage initialSection="months" /></SuspensePage> },
          {
            path: 'budget',
            element: <SuspensePage><BudgetLayout /></SuspensePage>,
            children: [
              { index: true, element: <SuspensePage><BudgetOverviewPage /></SuspensePage> },
              { path: 'spending/:categoryId', element: <SuspensePage><CategoryDetailPage /></SuspensePage> },
              { path: 'transactions', element: <SuspensePage><BudgetTransactionsPage /></SuspensePage> },
              { path: 'subscriptions', element: <SuspensePage><SubscriptionsPage /></SuspensePage> },
              { path: 'envelopes', element: <SuspensePage><EnvelopesPage /></SuspensePage> },
              // Addresses of the former seven tabs, kept for bookmarks and the links in old release
              // notes: the cash flow joined the month's page, the queue to classify is a filter of
              // the operations, and the budget's settings moved to Settings.
              { path: 'spending', element: <KeepHashRedirect to="/budget" /> },
              { path: 'review', element: <KeepHashRedirect to={TO_REVIEW_PATH} /> },
              { path: 'settings', element: <KeepHashRedirect to={BUDGET_SETTINGS_PATH} /> },
            ],
          },
          { path: 'sync', element: <SuspensePage><SyncPage /></SuspensePage> },
          { path: 'sync/callback', element: <SuspensePage><SyncPage /></SuspensePage> },
          // Louve Invest's OAuth redirect URI (LouveSyncService.CALLBACK_PATH).
          { path: 'sync/louve/callback', element: <SuspensePage><SyncPage /></SuspensePage> },
          { path: 'settings', element: <SuspensePage><SettingsPage /></SuspensePage> },
          { path: 'family', element: <SuspensePage><FamilyDashboardPage /></SuspensePage> },
          { path: 'settings/family', element: <SuspensePage><FamilySettingsPage /></SuspensePage> },
          { path: 'settings/contributors', element: <SuspensePage><ContributorsPage /></SuspensePage> },
          { path: 'admin', element: <SuspensePage><RequireAdmin><AdminPage /></RequireAdmin></SuspensePage> },
        ],
      },
    ],
  },
  {
    path: '/activate/:token',
    element: (
      <SuspensePage>
        <ActivationPage />
      </SuspensePage>
    ),
  },
  {
    element: <ErrorLayout />,
    children: [
      { path: '/error/403', element: <SuspensePage><ForbiddenPage /></SuspensePage> },
      { path: '/error/500', element: <SuspensePage><ServerErrorPage /></SuspensePage> },
      { path: '*', element: <SuspensePage><NotFoundPage /></SuspensePage> },
    ],
  },
]

// On every top-level route too, for the shell itself and the pages outside it.
export const router = createBrowserRouter(
  routes.map((route) => ({ ...route, errorElement: <RouteError /> })),
)
