"""A synthetic Crédit Agricole (CA-Connect + customer space) for the tests. No real data.

Shapes come from the shape-only reports in #794. Each body or field is marked:
  # LIVE            seen on a real account: login steps up to AUTHENTICATED, keys_layout, redirect_url,
                    security/user, the interstitial sequence, synthesis item keys, family-keyed answers,
                    empty-body families, product codes 00001 and 00371, cookie names, and the product codes
                    posted in #794 on 2026-12-18 (00009, 00011, 00026, 00934, 00052);
  # POSTED          posted in #794 from a live run on another account, not re-checked since: the code 00913.
                    Its PLACEMENTS family is inferred: a live run on #1415 listed parts sociales there, code
                    not reported, so the pair itself was never seen;
  # PUBLIC JS ONLY  read from the bank's public JavaScript, never seen live: af/* bodies,
                    error keys, STRUCTURE_CHOICE, STRONG_AUTHENTICATION_INITIATED,
                    NEW_DEVICE_STRONG_AUTHENTICATION_FINALIZED. The af/* URLs and their order were also seen
                    in a live browser login (REA, #794), without bodies;
  # GUESSED         in neither source: other af/* step names (matched by pattern only), value types,
                    the wrong-code error body and status, and forms the sidecar tolerates unseen;
  # INVENTED        test-only data with no bank counterpart (product codes 999xx, the LEFTOVER cookie).
Every value (identifier, uuids, amounts, labels, tokens) is invented.
"""

import json
from urllib.parse import parse_qs, urlsplit

import httpx

EC = "espace-client.credit-agricole.fr"
CAC = "client.ca-connect.credit-agricole.fr"
IDENTIFIER = "12345678901"
CODE = "135790"
LAYOUT = ["3", "9", "2", "0", "1", "8", "4", "7", "5", "6"]  # LIVE: a list of 10 digit strings, shown 4 x 3
POSITIONS = [LAYOUT.index(d) for d in CODE]
SMS_CODE = "246801"
STRUCTURE_ID = "99901"
EC_STATE = "S" * 64
AUTH_CODE = "fake-auth-code-0001"
DAV = "detail-dav.credit-agricole.fr"
DAV_PAGE = f"https://{DAV}/ca-test/fe/"
DAV_CLIENT = "dav-client-0001"
DAV_STATE = "D" * 64
DAV_CODE = "fake-dav-code-0001"
CONTEXT_ID = "00000000-0000-4000-8000-0000000000c1"
SECRETS = ("dav-xsrf-0001", "fake-dav-session",
           "ec-xsrf-0001", "ec-xsrf-0002", "cac-xsrf-0001", "fake-maui-0001", "fake-session-live", "fake-pssid",
           "fake-refresh", "fake-browser")

# A public file (CA-Connect's app-config.json), read without logging in; these entries are invented.
APP_CONFIG = {
    "identifiantMaxLength": 16,
    "regionalBanks": [
        {"name": "Caisse Test Nord", "identifier": "ca-test-nord", "structureId": STRUCTURE_ID},
        {"name": "Caisse Test Sud", "identifier": "ca-test-sud", "structureId": "99902"},
        {"name": "Banque Chalus", "identifier": "banque-chalus", "structureId": "99903"},
    ],
}

# LIVE (shape): anonymous, then logged in (`state: null`).
USER_ANONYMOUS = {"id": None, "sid": "00000000-0000-4000-8000-000000000001", "cael": None, "partnerId": None,
                  "authenticatedPartnerId": None, "marche": None, "structureId": 99901, "state": EC_STATE,
                  "csid": "00000000-0000-4000-8000-000000000002", "roles": []}
USER_LOGGED = {**USER_ANONYMOUS, "id": "u" * 64, "authenticatedPartnerId": "1234", "marche": "PARTICULIER",
               "state": None}

# LIVE: the interstitial sequence, empty and with a first visit pending. KYC: the key is LIVE, true never seen.
NO_INTERSTITIAL = {"interstitials": [], "isKYCRequired": False, "isMpeRequired": False, "landingPage": "",
                   "mpeSsoVersion": 1}
FIRST_VISIT = {**NO_INTERSTITIAL, "interstitials": ["PREMIERE-CONNEXION"]}
KYC = {**NO_INTERSTITIAL, "isKYCRequired": True}


def synthesis_item(code: str, family: str, ident: str, solde, label: str = "COMPTE TEST",
                   numero: str = "00000000001") -> dict:
    """The item keys of `synthesis/contract/data` are LIVE; `solde` a JSON number is LIVE, the other value types
    are GUESSED."""
    return {
        "categorie_etablissement": "X", "cdo_niveau3": "N3", "cdo_niveau4": "N4", "code_devise": "EUR",
        "code_grande_famille": family, "code_produit": code, "code_role_intervenant_contrat": "T",
        "id_element_contrat": ident, "id_parcours": "DETAIL-COMPTE-DAV" if code == "00001" else None,
        "id_partenaire_consommateur": "p-0001", "libelle": label, "libelle_produit_commercial": label,
        "libelle_role_intervenant_contrat": "Titulaire", "motif_non_valorisation": None,
        "numero_compte": numero, "position": 1, "solde": solde, "solde_valeur": solde,
    }


# LIVE: the family names, all posted in #794 (CARTES and SERVICES are not read).
FAMILIES = ("COMPTES", "EPARGNE", "CREDITS", "PLACEMENTS", "ASSURANCES", "CARTES", "SERVICES")


def keyed(family: str, items: list | None) -> bytes:
    """LIVE: an object keyed by every family, the requested one filled, the others [] or null."""
    body = {f: ([] if i % 2 else None) for i, f in enumerate(FAMILIES)}
    body[family] = items
    return json.dumps(body).encode()


def synthesis_bodies() -> dict[str, bytes]:
    current = synthesis_item("00001", "COMPTES", "ec-0001", None, "COMPTE DE DEPOT TEST")  # LIVE code
    livret = synthesis_item("00371", "EPARGNE", "ec-0002", None, "LIVRET A TEST", "00000000002")  # LIVE code
    cel = synthesis_item("00009", "EPARGNE", "ec-0005", None, "CEL TEST", "00000000005")  # LIVE code
    other = synthesis_item("99991", "EPARGNE", "ec-0006", None, "EPARGNE TEST", "00000000006")  # INVENTED code
    return {
        "COMPTES": number_body("COMPTES", [current], ["1234.56"]),
        "EPARGNE": number_body("EPARGNE", [livret, cel, other], ["10000.10", "2500.00", "300.00"]),
        "CREDITS": b"",  # LIVE: an empty family can answer 200 with an empty body
        "PLACEMENTS": number_body("PLACEMENTS", placements(), PLACEMENT_SOLDES),
        # POSTED: a non-life insurance contract comes back without a balance. INVENTED code.
        "ASSURANCES": keyed("ASSURANCES", [synthesis_item("99993", "ASSURANCES", "ec-0004", None, numero="00000000004")]),
    }


def placements() -> list[dict]:
    """LIVE (product codes): PEL, securities account, PEA-PME and the PEA's cash account. POSTED: the parts
    sociales code, in a family inferred from #1415 (the pair was never seen)."""
    return [
        synthesis_item("00011", "PLACEMENTS", "ec-0007", None, "PEL TEST", "00000000007"),
        synthesis_item("00026", "PLACEMENTS", "ec-0008", None, "COMPTE TITRES TEST", "00000000008"),
        synthesis_item("00913", "PLACEMENTS", "ec-0003", None, "PARTS SOCIALES TEST", "00000000003"),  # POSTED, inferred
        synthesis_item("00934", "PLACEMENTS", "ec-0009", None, "PEA PME TEST", "00000000009"),
        synthesis_item("00052", "PLACEMENTS", "ec-0010", None, "COMPTE ESPECE PEA TEST", "00000000010"),
    ]


PLACEMENT_SOLDES = ["8000.00", "1520.35", "15.25", "3000.50", "120.25"]


def placement() -> dict:
    return synthesis_item("99992", "PLACEMENTS", "ec-0011", None, "PLACEMENT TEST", "00000000011")  # INVENTED code


def number_body(family: str, items: list[dict], soldes: list[str]) -> bytes:
    """A keyed body whose `solde` fields are raw JSON numbers, written exactly as given."""
    marked = [dict(item, solde=f"@@{i}@@", solde_valeur=None) for i, item in enumerate(items)]
    text = keyed(family, marked).decode()
    for i, solde in enumerate(soldes):
        text = text.replace(f'"@@{i}@@"', solde)
    return text.encode()


# GUESSED: the sitemap nesting was not posted from a live run; the walk accepts both forms.
SITEMAP = [{"id_parcours": "DETAIL-COMPTE-DAV", "remote": {"url_parcours": DAV_PAGE}},
           {"id_parcours": "TITR", "url_parcours": "https://titr.credit-agricole.fr/"}]

# LIVE (shape): the flat journey config, `$1` standing for the first path segment, no `/api`.
DAV_CONFIG = {"bffRootUrl": "https://detail-dav.credit-agricole.fr/$1/bff", "clientId": DAV_CLIENT,
              "xConnectUrl": "https://client.ca-connect.credit-agricole.fr/authorize",
              "redirectUrl": "https://detail-dav.credit-agricole.fr/$1/fe/", "userPath": "/security/user",
              "loginPath": "/security/login", "logoutPath": "/security/standalonelogout",
              "sessionWarningRatio": 0.85}  # invented: a float, as any config may hold


def operation(ident: str, montant, label: str, when: str = "lundi 7 décembre 2026") -> dict:
    """LIVE: the operation keys of `operations/imputees`; every value invented."""
    return {"id": ident, "montant": montant, "codeFamilleOperation": 1, "codeTypeOperation": 2,
            "libelleTypeOperation": "PRELEVEMENT", "libelleOperation": label, "libelleComplementaire": "REF 0001",
            "libelleComplementaire2": "", "libelleEnrichi": None, "logoUrl": None, "adresseOperation": None,
            "idCreancier": "FR00ZZZ000000", "idEmetteur": None, "referenceClient": "C-0001",
            "referenceMandat": "M-0001", "dateOperationAffichee": when, "dateValeurAffichee": when,
            "dateImputationAffichee": when + " à 14h05"}


def operations_page(has_next: bool = False) -> dict:
    """LIVE: the keys of an `operations/imputees` answer, blocks of one day each. Its cumulative paging is POSTED
    (#794), `hasNext` true never seen on the owner's account."""
    first = [operation("00000000-0000-4000-8000-0000000000a1", -42.1, "PRLV SEPA EXEMPLE"),
             dict(operation("00000000-0000-4000-8000-0000000000a2", 1500.0, "VIR SALAIRE EXEMPLE"),
                  libelleEnrichi="Salaire Exemple")]
    second = [operation("00000000-0000-4000-8000-0000000000a3", -3.99, "CB EXEMPLE", "vendredi 4 decembre 2026 à 9h30")]
    return {"hasNext": has_next, "nombreOperations": 3, "operationBlocs": [
        {"dateOperationAffichee": "lundi 7 décembre 2026", "nombreOperations": 2, "operationDetails": first},
        {"dateOperationAffichee": "vendredi 4 décembre 2026", "nombreOperations": 1, "operationDetails": second},
    ]}


# LIVE: pending operations with null blocks.
PENDING = {"hasError": False, "montant": -12.0, "nombreOperations": 2,
           "carteDebitImmediat": {"nombreOperations": 1, "operationBlocs": None},
           "autreOperation": {"nombreOperations": 1, "operationBlocs": None}}


class FakeBank:
    """Plays both hosts. `scenario` picks the answer to the login; every call is recorded."""

    def __init__(self, scenario: str = "plain") -> None:
        self.scenario = scenario
        self.calls: list[tuple[str, str, str, dict, dict, object]] = []
        self.polls = 0
        self.approve_after = 2  # SécuriPass polls until the member approves
        self.fe_query: dict | None = None
        self.validated = False
        self.logged_in = False
        self.interstitials = NO_INTERSTITIAL
        self.synthesis = synthesis_bodies()
        self.session_status = 200
        self.redirect_state = EC_STATE
        self.redirect_302 = False
        self.redirect_url: str | None = None  # another redirect_url than the customer-space callback
        self.layout: object = LAYOUT
        self.af: object = None  # the `af` methods offered, when a scenario does not set them
        # CA-Connect BFF endpoint -> an HTTP status or an exception to answer with instead.
        self.broken: dict[str, object] = {}
        self.cac_xsrf = "cac-xsrf-0001"  # the XSRF tokens the bank sets at authorize and at security/login
        self.ec_xsrf = "ec-xsrf-0002"
        self.sitemap = SITEMAP
        self.sso_status = 200
        self.nav_context_id: str | None = None
        self.dav_pages = [operations_page()]
        self.dav_config = DAV_CONFIG
        self.dav_authorize = "302"  # or "page" (silent SSO refused), "bad_state"
        self.journey_elsewhere = False
        self.logout_status = 200
        self.on_imputees = None
        self.dav_cookie: str | list[str] | None = None  # other cookies the journey's login sets
        self.unused_read_error: Exception | None = None
        self.read_timeouts: dict[str, float] = {}  # path -> the client's timeout on its last call
        self.ec_cookies: tuple[str, ...] = ()  # cookies the customer space sets when it opens a journey

    def paths(self, path: str) -> list[tuple]:
        return [c for c in self.calls if c[2] == path]

    @staticmethod
    def json(body, status: int = 200, cookies: tuple[str, ...] = ()) -> httpx.Response:
        # Encoded here, so a test can have the bank set a non-ASCII cookie.
        headers = [("content-type", "application/json")] + [("set-cookie", c.encode()) for c in cookies]
        return httpx.Response(status, headers=headers, content=json.dumps(body).encode())

    def __call__(self, request: httpx.Request) -> httpx.Response:
        url = urlsplit(str(request.url))
        query = parse_qs(url.query, keep_blank_values=True)
        body = json.loads(request.content) if request.content else None
        self.calls.append((request.method, url.hostname, url.path, query, dict(request.headers), body))
        self.read_timeouts[url.path] = request.extensions["timeout"]["read"]
        cookies = request.headers.get("cookie", "")
        if url.hostname == CAC:
            return self.ca_connect(request, url.path, query, body, cookies)
        if url.hostname == EC:
            return self.customer_space(request, url.path, query, cookies)
        if url.hostname == DAV:
            return self.detail_dav(request, url.path, query, body, cookies)
        if url.hostname == "autre.credit-agricole.fr":
            return httpx.Response(200, headers=[("content-type", "text/html")], content=b"<html></html>")
        return httpx.Response(404)

    def ca_connect(self, request, path, query, body, cookies) -> httpx.Response:
        if path == "/fe/assets/configuration/app-config.json":
            return self.json(APP_CONFIG)
        if path == "/authorize":
            assert request.headers["accept"] == "*/*"  # LIVE: text/html gets a 406
            if "silent" in query:  # GUESSED: redirect_url answered through a 302
                return httpx.Response(302, headers=[("location", self.callback())])
            if query.get("client_id") == [DAV_CLIENT]:
                # LIVE: the journey's silent authorize, 302 straight back with code and state.
                assert "MAUI_J_SESSION_ID=fake-maui-0001" in cookies, "CA-Connect's session cookie"
                assert query["redirect_uri"] == [DAV_PAGE] and query["state"] == [DAV_STATE], query
                assert set(query) == {"client_id", "redirect_uri", "response_type", "scope", "marche_derive", "state"}
                if self.dav_authorize == "page":
                    return httpx.Response(200, headers=[("content-type", "text/html")], content=b"<html></html>")
                state = "E" * 64 if self.dav_authorize == "bad_state" else DAV_STATE
                return httpx.Response(302, headers=[("location", f"{DAV_PAGE}?code={DAV_CODE}&state={state}")])
            assert set(query) == {"client_id", "redirect_uri", "response_type", "scope", "marche_derive", "state",
                                  "structure_id", "nav_context"}, query
            assert query["state"] == [EC_STATE] and query["structure_id"] == [STRUCTURE_ID]
            # LIVE: a 302 to /fe/ with the same query, which every BFF call then carries, and the cookie names
            # (MAUI_J_SESSION_ID on .credit-agricole.fr, browserId, XSRF-TOKEN). GUESSED: the attributes.
            self.fe_query = query
            return httpx.Response(302, headers=[
                ("location", f"/fe/?{request.url.query.decode()}"),
                ("set-cookie", f"XSRF-TOKEN={self.cac_xsrf}; Path=/; Secure".encode()),
                ("set-cookie", "MAUI_J_SESSION_ID=fake-maui-0001; Domain=.credit-agricole.fr; Path=/; Secure"),
                ("set-cookie", "browserId=fake-browser; Path=/; Secure; Expires=Fri, 01 Jan 2100 00:00:00 GMT"),
            ])
        if path == "/fe/":
            return httpx.Response(200, headers=[("content-type", "text/html")], content=b"<html></html>")
        assert path.startswith("/bff/api/"), path
        assert query.get("fe") == ["true"], "fe=true on every BFF call"  # LIVE
        assert {k: v for k, v in query.items() if k != "fe"} == self.fe_query, "the /fe/ query authorize landed on"
        assert request.headers.get("corr_id")
        endpoint = path.removeprefix("/bff/api/")
        broken = self.broken.get(endpoint)
        if isinstance(broken, Exception):
            raise broken
        if broken is not None:
            return httpx.Response(broken, headers=[("content-type", "text/html")], content=b"<html></html>")
        if endpoint != "context":
            assert request.headers.get("x-xsrf-token") == "cac-xsrf-0001", "CA-Connect's own XSRF token"
            assert request.headers.get("x-auth-login") == IDENTIFIER
        sc = self.scenario
        if endpoint == "context":
            if self.validated:
                return self.authenticated()
            if sc == "structure_choice":
                return self.json({"step": "STRUCTURE_CHOICE"})  # PUBLIC JS ONLY
            return self.json({"step": "LOGIN_INITIATED"})  # LIVE
        if endpoint == "authentication/username":
            assert body == {"username": IDENTIFIER}
            if sc == "captcha":
                return self.json({"step": "LOGIN_INITIATED", "captcha": True})  # LIVE: a truthy flag (exact value not recorded)
            return self.json({"step": "LOGIN_INITIATED"})  # LIVE: no captcha key
        if endpoint == "authentication/keypad":
            layout = LAYOUT[:9] + ["3"] if sc == "bad_layout" else self.layout
            return self.json({"step": "LOGIN_KEYPAD_REQUESTED", "keys_layout": layout})  # LIVE
        if endpoint == "authentication/login":
            # LIVE: {identifiant, liste_touches}, no token and no browserMetaData.
            assert set(body) == {"identifiant", "liste_touches"} and body["identifiant"] == IDENTIFIER
            issued = list(self.layout) if isinstance(self.layout, (str, list)) else LAYOUT  # the layout it sent
            typed = "".join(str(issued[p]) for p in json.loads(body["liste_touches"]))
            # PUBLIC JS ONLY: the error keys (auth_brand_new: INVENTED, an unknown one).
            error = {"expired": "auth_keypad_expired", "locked": "auth_account_locked",
                     "no_method": "strong_auth_no_method_available", "new_error": "auth_brand_new"}.get(sc)
            if typed != CODE:
                error = "auth_keypad_ko"
            if error:
                # GUESSED: the error body and its HTTP status (never seen; not 2xx here).
                return self.json({"step": "LOGIN_KEYPAD_REQUESTED", "errors": [{"key": error}]}, 400)
            # PUBLIC JS ONLY: STRONG_AUTHENTICATION_INITIATED and its `af` methods.
            if sc in ("securipass", "new_device", "securipass_timeout", "securipass_restart", "securipass_then_sms",
                      "securipass_then_device"):
                methods = ["securipass", "sms"] if self.af is None else self.af
                return self.json({"step": "STRONG_AUTHENTICATION_INITIATED", "af": methods})
            if sc in ("sms", "sms_locked", "sms_then_securipass"):
                return self.json({"step": "STRONG_AUTHENTICATION_INITIATED", "af": ["sms"]})
            if sc == "unknown_method":
                return self.json({"step": "STRONG_AUTHENTICATION_INITIATED", "af": ["carte"]})
            return self.authenticated()
        # PUBLIC JS ONLY from here: the af/* routes, their bodies, STRONG_AUTHENTICATION_INITIATED and
        # NEW_DEVICE_STRONG_AUTHENTICATION_FINALIZED. GUESSED: every other step name below (the
        # *_SECURIPASS_NOTIFICATION_REQUESTED, *SMS_OTP_REQUESTED, *SMS_OTP_RETRY_REQUESTED and *_VALIDATED ones),
        # and af_securipass_validation_status.
        if endpoint == "af/securipass/request" and request.method == "GET":
            return self.json({"step": "STRONG_AUTHENTICATION_SECURIPASS_NOTIFICATION_REQUESTED"})
        if endpoint == "af/securipass/validate" and request.method == "GET":
            self.polls += 1
            if self.polls < self.approve_after or sc == "securipass_timeout":
                return self.json({"step": "STRONG_AUTHENTICATION_SECURIPASS_NOTIFICATION_REQUESTED",
                                  "af_securipass_validation_status": "wait"})
            if sc == "securipass_restart":  # refused or expired: back to the method choice
                return self.json({"step": "STRONG_AUTHENTICATION_INITIATED", "af": ["securipass", "sms"]})
            if sc == "securipass_then_sms":
                return self.json({"step": "STRONG_AUTHENTICATION_SMS_OTP_REQUESTED"})
            if sc == "new_device":
                return self.json({"step": "NEW_DEVICE_STRONG_AUTHENTICATION_FINALIZED"})
            if sc == "securipass_then_device":
                # GUESSED: the live browser login (REA, #794) was asked for SécuriPass, then a device validation.
                self.scenario, self.polls = "new_device", 0
                return self.json({"step": "NEW_DEVICE_STRONG_AUTHENTICATION_INITIATED", "af": ["securipass"]})
            self.validated = True
            return self.json({"step": "STRONG_AUTHENTICATION_SECURIPASS_VALIDATED"})
        if endpoint == "af/device/validate" and request.method == "GET":
            self.validated = True
            return self.json({"step": "NEW_DEVICE_STRONG_AUTHENTICATION_VALIDATED"})
        if endpoint == "af/confirmation" and request.method == "POST":
            return self.json({"step": "STRONG_AUTHENTICATION_SMS_OTP_REQUESTED"})
        if endpoint == "af/validate" and request.method == "POST":
            if body != {"code_otp": SMS_CODE}:
                # PUBLIC JS ONLY: auth_account_locked; GUESSED: strong_auth_otp_ko, any unmapped key.
                error = "auth_account_locked" if sc == "sms_locked" else "strong_auth_otp_ko"
                return self.json({"step": "STRONG_AUTHENTICATION_SMS_OTP_RETRY_REQUESTED", "errors": [{"key": error}]})
            if sc == "sms_then_securipass":
                self.scenario = "securipass"
                return self.json({"step": "STRONG_AUTHENTICATION_SECURIPASS_NOTIFICATION_REQUESTED"})
            self.validated = True
            return self.json({"step": "STRONG_AUTHENTICATION_SMS_OTP_VALIDATED"})
        return httpx.Response(404)

    def authenticated(self) -> httpx.Response:
        # LIVE: `code` and `state` come inside the JSON redirect_url, not in a 302.
        url = f"https://{CAC}/authorize?silent=1" if self.redirect_302 else self.redirect_url or self.callback()
        return self.json({"step": "AUTHENTICATED", "redirect_url": url})

    def callback(self) -> str:
        return f"https://{EC}/?code={AUTH_CODE}&state={self.redirect_state}"

    def customer_space(self, request, path, query, cookies) -> httpx.Response:
        assert request.method == "GET" or path == "/bff/api/context/sso/v1", "no other write to the customer space"
        assert request.headers.get("correlationid")
        live = "SESSION_ID=fake-session-live" in cookies and "PSSID=fake-pssid" in cookies
        if path == "/bff/api/security/user":
            if self.session_status != 200:
                return httpx.Response(self.session_status)
            if live and self.logged_in:
                return self.json(USER_LOGGED)
            return self.json(USER_ANONYMOUS, cookies=("XSRF-TOKEN=ec-xsrf-0001; Path=/; Secure",
                                                      "SESSION_ID=fake-session-anon; Path=/; Secure"))
        if request.headers.get("x-xsrf-token") not in ("ec-xsrf-0001", "ec-xsrf-0002"):
            return httpx.Response(403)  # the customer space's own XSRF token, never CA-Connect's
        if path == "/bff/api/security/login":
            # LIVE: the query, and the cookie names (USER_LOGGED, also LIVE, is left out). GUESSED: the
            # attributes (Domain, Expires, Max-Age); INVENTED: the values and LEFTOVER (a deleted cookie).
            assert query == {"code": [AUTH_CODE], "state": [EC_STATE], "redirect_uri": [f"https://{EC}/"]}, query
            self.logged_in = True
            return self.json({}, cookies=(
                "SESSION_ID=fake-session-live; Path=/; Secure",
                f"PSSID=fake-pssid; Domain={EC}; Path=/; Secure",
                "SESSION_EXPIRES_AT=4102444800000; Path=/; Secure; Expires=Fri, 01 Jan 2100 00:00:00 GMT",
                "SESSION_REFRESH=fake-refresh; Path=/; Secure; Max-Age=3600",
                "LEFTOVER=gone; Path=/; Max-Age=0",
                f"XSRF-TOKEN={self.ec_xsrf}; Path=/; Secure"))
        if not live:
            return httpx.Response(401)
        if path == "/bff/api/navigation/sitemap":
            return self.json(self.sitemap)
        if path == "/bff/api/context/sso/v1":
            body = json.loads(request.content)
            assert set(body) == {"id_parcours", "nav_context"} and isinstance(body["nav_context"], str)
            if self.sso_status == 403:  # LIVE: a pending interstitial blocks every journey
                return httpx.Response(403, content=b"Interstitial block: you must complete required interstitial.")
            context = {"context_id": CONTEXT_ID, "iidc": "00000000-0000-4000-8000-0000000000c2", "init_context": "x"}
            if self.nav_context_id:  # not on the live account
                context["nav_context_id"] = self.nav_context_id
            return self.json(context, cookies=self.ec_cookies)  # LIVE: the body
        if path == "/bff/api/interstitials/post_authentication_journey_sequence":
            return self.json(self.interstitials)
        if path == "/bff/api/synthesis/contract/data":
            family = query["code_grande_famille"]
            assert len(family) == 1, "one call per family"
            raw = self.synthesis[family[0]]
            if isinstance(raw, int):
                return httpx.Response(raw)
            return httpx.Response(200, headers=[("content-type", "application/json")], content=raw)
        return httpx.Response(404)

    def detail_dav(self, request, path, query, body, cookies) -> httpx.Response:
        logged = "DAVSID=fake-dav-session" in cookies
        if path == "/ca-test/fe/":
            assert query["context_id"] == [CONTEXT_ID] and query["sso"] == ["AzCode"]
            assert query.get("nav_context_id") == ([self.nav_context_id] if self.nav_context_id else None)
            if self.journey_elsewhere:
                return httpx.Response(302, headers=[("location", "https://autre.credit-agricole.fr/ca-test/fe/")])
            return httpx.Response(200, headers=[("content-type", "text/html")],
                                  content=b'<html><head><base href="/ca-test/fe/"></head></html>')
        if path == "/ca-test/fe/assets/configuration/app-config.json":
            return self.json(self.dav_config)
        assert path.startswith("/ca-test/bff/"), path
        endpoint = path.removeprefix("/ca-test/bff/")
        if endpoint == "security/standalonelogout":
            assert request.method == "POST"
            return httpx.Response(self.logout_status, headers=[("set-cookie", "DAVSID=; Path=/; Max-Age=0")])
        if endpoint == "security/user":
            return self.json({"id": None, "state": DAV_STATE}, cookies=("XSRF-TOKEN=dav-xsrf-0001; Path=/; Secure",))
        assert request.headers.get("x-xsrf-token") == "dav-xsrf-0001", "the journey's own XSRF token"
        if endpoint == "security/login":
            assert request.method == "POST" and body == {"code": DAV_CODE, "state": DAV_STATE, "redirectUrl": DAV_PAGE}
            extra = [self.dav_cookie] if isinstance(self.dav_cookie, str) else self.dav_cookie or []
            return self.json({}, cookies=("DAVSID=fake-dav-session; Path=/; Secure", *extra))
        if not logged:
            return httpx.Response(401)
        if endpoint == "context":
            expected = {"contextId": [CONTEXT_ID]}
            if self.nav_context_id:
                expected["navContextId"] = [self.nav_context_id]
            assert query == expected, query
            return self.json({"codeCR": "99999", "marche": "particulier", "codeCharte": "V",
                              "listeHabilitations": [], "navigation": None, "hasAlreadySession": False})
        if endpoint in ("compte/detail", "operations/a-venir/information"):
            if self.unused_read_error:
                raise self.unused_read_error
            # LIVE: read before the operations. GUESSED: this body, as the sidecar uses only the status.
            return self.json({"hasError": False, "nombreOperations": 2, "montant": -12.0})
        if endpoint == "operations/imputees":
            assert self.paths("/ca-test/bff/compte/detail"), "read in the probe's order"
            assert self.paths("/ca-test/bff/operations/a-venir/information"), "read in the probe's order"
            if self.on_imputees:
                self.on_imputees()
            served = len(self.paths("/ca-test/bff/operations/imputees")) - 1
            return self.json(self.dav_pages[min(served, len(self.dav_pages) - 1)])
        if endpoint == "operations/a-venir/detail":
            return self.json(PENDING)
        return httpx.Response(404)
