-- PostgreSQL V173__crowdfunding_loan: each crowdfunding loan, finished ones included, and its
-- schedule, paid and scheduled.
CREATE TABLE IF NOT EXISTS crowdfunding_loan (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id INTEGER NOT NULL,
    provider TEXT NOT NULL,
    product TEXT NOT NULL,
    project_key TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT,
    rate_percent TEXT,
    collected_on TEXT,
    maturity_on TEXT,
    invested_eur TEXT NOT NULL,
    capital_repaid_eur TEXT NOT NULL,
    repaid INTEGER NOT NULL CHECK (repaid IN (0, 1)),
    late INTEGER NOT NULL CHECK (late IN (0, 1)),
    last_synced_at TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    CONSTRAINT uk_crowdfunding_loan_account_id_product_project_key UNIQUE (account_id, product, project_key),
    CONSTRAINT ck_crowdfunding_loan_amounts CHECK ((dec_cmp(invested_eur, '0') >= 0) AND (dec_cmp(capital_repaid_eur, '0') >= 0)),
    CONSTRAINT crowdfunding_loan_account_id_fkey FOREIGN KEY (account_id) REFERENCES account(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS crowdfunding_instalment (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    loan_id INTEGER NOT NULL,
    number INTEGER,
    status TEXT NOT NULL,
    paid INTEGER NOT NULL CHECK (paid IN (0, 1)),
    due_on TEXT,
    paid_on TEXT,
    amount_eur TEXT,
    capital_owed_before_eur TEXT,
    capital_eur TEXT,
    interest_eur TEXT,
    bonus_eur TEXT,
    penalty_eur TEXT,
    extended INTEGER NOT NULL CHECK (extended IN (0, 1)),
    CONSTRAINT crowdfunding_instalment_loan_id_fkey FOREIGN KEY (loan_id) REFERENCES crowdfunding_loan(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_crowdfunding_instalment_loan_id_due_on ON crowdfunding_instalment (loan_id, due_on);
