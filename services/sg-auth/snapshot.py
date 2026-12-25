"""Reads every account of a signed-in session into the shape the backend imports.

One account that cannot be read stops the whole read: a partial snapshot must never
replace a good one. Products Picsou does not import in this slice are listed apart.
"""

import logging

import accounts_parser as ap

log = logging.getLogger("sg-auth")


MAX_NAME_LENGTH = 100
REPRESENTATION_SUFFIX = " (représentation)"


async def read(session) -> dict:
    accounts, unsupported = [], []
    for account in ap.parse_accounts(await session.accounts()):
        external_id = "sg_" + account.number
        if account.kind is None:
            unsupported.append({"externalId": external_id, "familyCode": account.product[:60]})
            continue
        if account.represented:
            prefix = account.label[: MAX_NAME_LENGTH - len(REPRESENTATION_SUFFIX)].rstrip()
            name = f"{prefix}{REPRESENTATION_SUFFIX}"
        else:
            name = account.label[:MAX_NAME_LENGTH]
        accounts.append({
            "externalId": external_id,
            "kind": account.kind,
            "name": name,
            "balance": str(account.balance),
            "currency": account.currency,
            "iban": account.iban,
            "snapshotComplete": True,
        })
    if not accounts:
        raise ap.FormatChanged("no account Picsou can import")
    log.info("SG snapshot accounts=%d unsupported=%d", len(accounts), len(unsupported))
    return {"accounts": accounts, "unsupported": unsupported}
