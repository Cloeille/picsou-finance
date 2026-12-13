import { bootstrap } from "../lib/flows.ts";
import { del, get, post, sql, type Scenario } from "../lib/scenario.ts";
import { sqlMember, storedSession } from "./connectors.ts";

const BASE = "/api/amex";

const amex: Scenario = {
  name: "connectors.amex",
  description:
    "American Express: status, sync and history recovery without a session, stored session states, member isolation",
  steps: [
    ...bootstrap(),
    ...sqlMember("member", "dominique"),
    get(`${BASE}/status`, { expect: 200 }),
    get(`${BASE}/status`, { as: "anon", expect: 401 }),
    post(`${BASE}/sync`, undefined, { expect: 422 }),
    del(`${BASE}/session`, { expect: 204 }),
    post(`${BASE}/history-recovery`, undefined, { expect: 422, note: "no session" }),
    storedSession("AMEX", { active: false, status: "FAILED", error: "SESSION_EXPIRED" }),
    get(`${BASE}/status`, { expect: 200 }),
    get(`${BASE}/status`, { as: "member", expect: 200 }),
    post(`${BASE}/sync`, undefined, { expect: 422 }),
    post(`${BASE}/history-recovery`, undefined, { expect: 422 }),
    del(`${BASE}/session`, { as: "member", expect: 204 }),
    get(`${BASE}/status`, { expect: 200 }),
    sql(
      "AMEX session queued",
      `UPDATE sidecar_session SET is_active = true, sync_status = 'QUEUED', last_sync_error = NULL, last_sync_started_at = NULL, last_sync_completed_at = NULL WHERE bank = 'AMEX'`,
    ),
    post(`${BASE}/sync`, undefined, { expect: 202 }),
    post(`${BASE}/history-recovery`, undefined, { expect: 202 }),
    del(`${BASE}/session`, { expect: 204 }),
    get(`${BASE}/status`, { expect: 200 }),
  ],
};

export const scenarios = [amex];
