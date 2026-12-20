"""One BPCE account read, including cookie changes across its token exchanges."""

import asyncio
import logging

import httpx
from fastapi import HTTPException
from picsou_sidecar.renewal import renewal_or_raise

from . import fetcher, per_client, replay
from .site import Site

log = logging.getLogger("bpce")


class AccountRead:
    """Own the latest verified session for one import, never across members."""

    def __init__(
        self, site: Site, cache: replay.TokenCache, transport: httpx.AsyncBaseTransport | None,
        state: str, deadline: float,
    ):
        self.site = site
        self.cache = cache
        self.transport = transport
        self.state = state
        self.deadline = deadline

    async def _token(self, **kwargs) -> str:
        result = await self.cache.get(self.state, transport=self.transport, **kwargs)
        if result.renewed_state is not None:
            self.state = result.renewed_state
        return result.access_token

    async def fetch_once(self) -> dict:
        token = await self._token(minimum_ttl=self.deadline)

        async def loan_token() -> str:
            return await self._token(chain=self.site.personal_loan)

        async def home_loan_token() -> str:
            app = self.site.home_loan
            return await self._token(
                authorize_url=app.authorize_url, token_url=app.token_url, chain=app.chain,
            )

        async def per_detail(contract_id: str, entity_code: str) -> dict:
            # An insurer refusal only affects this PER, not the bank session.
            chain = self.site.per.chain
            for _ in range(2):
                try:
                    per_token = await self._token(chain=chain)
                except replay.SessionExpired:
                    raise replay.UpstreamError("PER grant refused") from None
                try:
                    return await per_client.fetch_per_detail(
                        self.site, per_token, contract_id, entity_code=entity_code,
                        routing_token=token, transport=self.transport,
                    )
                except replay.SessionExpired:
                    self.cache.evict(self.state, chain=chain)
            raise replay.UpstreamError("PER token refused twice") from None

        return await fetcher.fetch_import(
            self.site, token, transport=self.transport, loan_token=loan_token,
            per_detail=per_detail, home_loan_token=home_loan_token,
        )

    async def _fetch_accounts(self) -> dict:
        try:
            return await self.fetch_once()
        except fetcher.TokenRefused:
            # A revoked bearer gets one replay. A rejected SSO grant goes straight to the user.
            self.cache.evict(self.state)
            for chain in (self.site.personal_loan, self.site.home_loan.chain, self.site.per.chain):
                self.cache.evict(self.state, chain=chain)
            return await self.fetch_once()

    async def run(self) -> dict:
        original = self.state
        try:
            async with asyncio.timeout(self.deadline):
                result = await self._fetch_accounts()
            if self.state != original:
                result["sessionState"] = self.state
            return result
        except replay.InvalidSessionState as exc:
            raise HTTPException(status_code=400, detail=exc.code) from None
        except replay.SessionExpired as exc:
            raise HTTPException(status_code=401, detail=exc.code) from None
        except TimeoutError:
            log.warning("accounts deadline exceeded")
            error = HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        except replay.ReplayError:
            error = HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        except fetcher.FetchError as exc:
            error = HTTPException(status_code=502, detail=exc.code)
        except Exception:
            log.error("accounts failed unexpectedly")
            error = HTTPException(status_code=500, detail="INTERNAL_ERROR")

        # A collection failure must never masquerade as an empty portfolio.
        return renewal_or_raise(self.state if self.state != original else None, error).model_dump()
