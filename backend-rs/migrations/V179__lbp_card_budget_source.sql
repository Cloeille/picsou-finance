-- The immediate-debit card budget cutoff is derived from the checking accounts written by the
-- latest complete La Banque Postale snapshot. Persist that set so a later explicit DISTINCT
-- conflict resolution applies the same cutoff instead of inferring it from every live account.
CREATE TABLE IF NOT EXISTS lbp_card_budget_source (
    account_id BIGINT NOT NULL,
    current_account_id BIGINT NOT NULL,
    CONSTRAINT pk_lbp_card_budget_source PRIMARY KEY (account_id, current_account_id),
    CONSTRAINT fk_lbp_card_budget_source_account FOREIGN KEY (account_id)
        REFERENCES account(id) ON DELETE CASCADE,
    CONSTRAINT fk_lbp_card_budget_source_current_account FOREIGN KEY (current_account_id)
        REFERENCES account(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_lbp_card_budget_source_current_account
    ON lbp_card_budget_source(current_account_id);
