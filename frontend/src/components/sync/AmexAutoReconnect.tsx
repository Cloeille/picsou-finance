import { useState } from "react"
import type { FormEvent } from "react"
import { ArrowsClockwise } from "@phosphor-icons/react"
import { useTranslation } from "react-i18next"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { Checkbox } from "@/components/ui/checkbox"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import {
  useDisableAmexAutoReconnect,
  useEnableAmexAutoReconnect,
  useProviderStatus,
} from "@/features/sync/hooks"
import { extractErrorMessage } from "@/lib/errors"

/**
 * Opt-in "automatic reconnection" of the AMEX session. Shown on an install that reports
 * `autoReconnect` (server/Docker, never the desktop app), to a connected member or to one whose
 * session lapsed but still holds a stored login (a relogin that needs a code or failed
 * temporarily keeps it), so the member can always opt out. The stored password is write-only:
 * the API never returns it, so the form always starts empty. Hiding the card unmounts the form,
 * so a password typed before the session lapsed is not kept for when it comes back.
 */
export function AmexAutoReconnect() {
  const status = useProviderStatus("amex")
  const stored = status.data?.autoReconnect
  if (stored === undefined || (!stored && status.data?.isActive !== true)) return null
  return <AutoReconnectCard stored={stored} />
}

function AutoReconnectCard({ stored }: { stored: boolean }) {
  const { t } = useTranslation()
  const enable = useEnableAmexAutoReconnect()
  const disable = useDisableAmexAutoReconnect()
  const [editing, setEditing] = useState(false)
  const [login, setLogin] = useState("")
  const [password, setPassword] = useState("")
  const [error, setError] = useState<string | null>(null)

  const busy = enable.isPending || disable.isPending
  const failure = (value: unknown) => setError(extractErrorMessage(value, t("sync.amex.autoReconnect.error")))

  const closeForm = () => {
    setError(null)
    setEditing(false)
    setLogin("")
    setPassword("")
  }

  const onToggle = (checked: boolean) => {
    setError(null)
    if (checked) {
      setEditing(true)
      return
    }
    if (editing) {
      closeForm()
      return
    }
    disable.mutate(undefined, { onError: failure })
  }

  const onSubmit = (event: FormEvent) => {
    event.preventDefault()
    setError(null)
    enable.mutate(
      { login: login.trim(), password },
      { onSuccess: closeForm, onError: failure },
    )
  }

  return (
    <Card size="sm">
      <CardContent className="space-y-3">
        <label className="flex cursor-pointer items-center gap-2">
          <Checkbox
            id="amex-auto-reconnect"
            checked={stored || editing}
            onCheckedChange={(checked) => onToggle(checked === true)}
            disabled={busy}
          />
          <span className="text-sm font-medium">{t("sync.amex.autoReconnect.label")}</span>
        </label>
        {editing && (
          <form onSubmit={onSubmit} className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="amex-auto-reconnect-login">{t("sync.amex.autoReconnect.login")}</Label>
              <Input
                id="amex-auto-reconnect-login"
                type="text"
                autoComplete="off"
                value={login}
                onChange={(e) => {
                  setError(null)
                  setLogin(e.target.value)
                }}
                maxLength={100}
                required
                disabled={busy}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="amex-auto-reconnect-password">{t("sync.amex.autoReconnect.password")}</Label>
              <Input
                id="amex-auto-reconnect-password"
                type="password"
                autoComplete="new-password"
                value={password}
                onChange={(e) => {
                  setError(null)
                  setPassword(e.target.value)
                }}
                maxLength={200}
                required
                disabled={busy}
              />
            </div>
            <p className="text-sm text-muted-foreground">{t("sync.amex.autoReconnect.notice")}</p>
            <div className="flex flex-wrap gap-2">
              <Button type="submit" size="sm" disabled={busy || !login.trim() || !password.trim()}>
                {enable.isPending && <ArrowsClockwise className="animate-spin" />}
                {enable.isPending ? t("sync.amex.autoReconnect.saving") : t("sync.amex.autoReconnect.save")}
              </Button>
              <Button type="button" variant="outline" size="sm" onClick={closeForm} disabled={busy}>
                {t("common.cancel")}
              </Button>
            </div>
          </form>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
      </CardContent>
    </Card>
  )
}
