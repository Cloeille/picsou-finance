-- Crowdfunding loans and their schedules (SQLite counterpart: V20__crowdfunding_loan.sql).
--
-- One row per loan of a CROWDFUNDING account, finished loans included, as its platform last
-- reported it: a loan is a product and a project key (the account's line has the same identity),
-- so a second subscription to a funded project adds to its loan. Each import rewrites a loan's
-- instalments, paid and scheduled. Nothing derived is stored: the interest received, the gain and
-- the capital still owed are computed on read. The rows belong to the account, which scopes them
-- to its member and removes them with it. provider and product carry no CHECK: the backend's
-- enums validate them, so another platform or product needs no table rebuild on SQLite.
CREATE TABLE IF NOT EXISTS crowdfunding_loan (
    id                 BIGSERIAL      PRIMARY KEY,
    account_id         BIGINT         NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    provider           VARCHAR(30)    NOT NULL,
    product            VARCHAR(20)    NOT NULL,
    project_key        VARCHAR(200)   NOT NULL,
    name               VARCHAR(255)   NOT NULL,
    status             VARCHAR(60),
    rate_percent       NUMERIC(9, 4),
    collected_on       DATE,
    maturity_on        DATE,
    invested_eur       NUMERIC(20, 8) NOT NULL,
    capital_repaid_eur NUMERIC(20, 8) NOT NULL,
    repaid             BOOLEAN        NOT NULL,
    late               BOOLEAN        NOT NULL,
    last_synced_at     TIMESTAMPTZ    NOT NULL,
    created_at         TIMESTAMPTZ    NOT NULL DEFAULT NOW(),
    updated_at         TIMESTAMPTZ    NOT NULL DEFAULT NOW(),
    CONSTRAINT uk_crowdfunding_loan_account_id_product_project_key UNIQUE (account_id, product, project_key),
    CONSTRAINT ck_crowdfunding_loan_amounts CHECK (invested_eur >= 0 AND capital_repaid_eur >= 0)
);

CREATE TABLE IF NOT EXISTS crowdfunding_instalment (
    id                      BIGSERIAL      PRIMARY KEY,
    loan_id                 BIGINT         NOT NULL REFERENCES crowdfunding_loan(id) ON DELETE CASCADE,
    number                  INTEGER,
    status                  VARCHAR(60)    NOT NULL,
    paid                    BOOLEAN        NOT NULL,
    due_on                  DATE,
    paid_on                 DATE,
    amount_eur              NUMERIC(20, 8),
    capital_owed_before_eur NUMERIC(20, 8),
    capital_eur             NUMERIC(20, 8),
    interest_eur            NUMERIC(20, 8),
    bonus_eur               NUMERIC(20, 8),
    penalty_eur             NUMERIC(20, 8),
    extended                BOOLEAN        NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_crowdfunding_instalment_loan_id_due_on ON crowdfunding_instalment (loan_id, due_on);
