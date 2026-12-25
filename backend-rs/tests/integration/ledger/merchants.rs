//! Ports of MerchantNormalizerTest and MerchantKnowledgeBaseTest, plus the seeded knowledge base.

use picsou::ledger::merchants::{KnowledgeBase, match_key, normalize, order_payee};
use picsou::ledger::model::{AliasMatchType, MerchantAlias, MerchantBrand};
use picsou::testing::TestApp;

#[test]
fn strips_payment_processor_wrapper_keeping_the_real_merchant() {
    assert_eq!(normalize(Some("PAYPAL *SPOTIFY 4357"), None), "Spotify");
    assert_eq!(normalize(Some("CB PAYPAL *NETFLIX"), None), "Netflix");
    assert_eq!(
        normalize(Some("SUMUP *BOULANGERIE DUPONT"), None),
        "Boulangerie Dupont"
    );
}

#[test]
fn keeps_the_name_in_front_of_the_star_unless_it_is_a_processor() {
    for (description, label) in [
        ("CB ANTHROPIC* CLAU FACT 010126 123456******3", "Anthropic"),
        ("CB AIRBNB * ABCDEF FACT 010126 123456******3", "Airbnb"),
        ("CB UBER *LIME HELP FACT 010126 123456******3", "Uber"),
        ("CARTE 01/01/26 UBER * TRIP", "Uber"),
        ("CARTE X1234 01/01 AIRBNB * ABCDEF", "Airbnb"),
        ("PAIEMENT PSC 0101 UBER *TRIP", "Uber"),
        ("PAIEMENT CB 0101 UBER *TRIP", "Uber"),
        ("AMZN Mktp FR*2K4AB1", "Amzn Mktp Fr"),
        // A holding group or an acquirer, on no shopfront.
        (
            "CB ADEO*LEROY MERL FACT 010126 123456******3",
            "Leroy Merl Fact",
        ),
        (
            "CB PPG*DOMADOO     FACT 010126 123456******3",
            "Domadoo Fact",
        ),
        ("CB ADEO*LEROY MERL 123456******3", "Leroy Merl"),
        ("01/01 PAYPAL *SPOTIFY", "Spotify"),
        ("PAYPAL EUROPE *SPOTIFY", "Spotify"),
        ("SQUARE *BOULANGERIE X", "Boulangerie X"),
        ("LEMONWAY*BOULANGERIE X", "Boulangerie X"),
        ("ALMA *BOULANGERIE X", "Boulangerie X"),
        ("VIVA WALLET *BOULANGERIE X", "Boulangerie X"),
        ("BKG*BOOKING.COM", "Booking.com"),
        (
            "REMBOURSEMENT CB 01/01 WL *STEAM PURCHASE",
            "Steam Purchase",
        ),
        // A short code nobody listed, alone in front of the star or behind the kind of operation.
        ("ZZZ*BOULANGERIE X", "Boulangerie X"),
        ("01/01 ZZZ *BOULANGERIE X", "Boulangerie X"),
        ("PAIEMENT CARTE 01/01 ZZZ *BOULANGERIE X", "Boulangerie X"),
        ("REMBOURSEMENT CB 01/01 ZZZ *BOULANGERIE X", "Boulangerie X"),
        ("REMBOURSEMENT CB 01/01 *BOULANGERIE X", "Boulangerie X"),
        ("REMBOURSEMENT CB 01/01 AIRBNB * ABCDEF", "Airbnb"),
        ("PRLV SEPA PAYPAL EUROPE *SPOTIFY", "Spotify"),
        ("STUDIO 54 123456*ABCDEF", "Studio 54"),
        (
            "FACTURE CARTE DU 010126 ZZZ *BOULANGERIE X",
            "Boulangerie X",
        ),
        // The card's last digits behind a star of their own.
        ("CARTE 01/01/26 AIRBNB * ABCDEF CB*1234", "Airbnb"),
        ("CARTE 01/01/26 BOULANGERIE X CB*1234", "Boulangerie X"),
        ("FACTURE CARTE DU 01/01/26 AIRBNB * ABCDEF", "Airbnb"),
        ("01/01 CB AIRBNB * ABCDEF", "Airbnb"),
        ("CB ZETTLE_*BOULANGERIE X", "Boulangerie X"),
        ("GOOGLE *YouTube", "Youtube"),
        // Uber Eats and Uber are two merchants, as are Amazon Prime and Amazon.
        ("UBER *EATS PENDING", "Uber Eats"),
        ("UBER *ONE MEMBERSHIP", "Uber One"),
        ("UBER BV *EATS", "Uber Eats"),
        ("AMZN *PRIME VIDEO", "Amazon Prime"),
        // Nothing but the kind of operation in front of the star.
        ("CB *BOULANGERIE X", "Boulangerie X"),
    ] {
        assert_eq!(normalize(None, Some(description)), label, "{description}");
    }
}

#[test]
fn ignores_masked_card_number_when_stripping_processor_prefix() {
    assert_eq!(
        normalize(
            None,
            Some(
                "CB BOULANGERIE X   FACT 300926                                                  123456******7"
            )
        ),
        "Boulangerie X Fact"
    );
    assert_eq!(
        normalize(
            None,
            Some("  CB BOULANGERIE X   FACT 300926\n123456******7")
        ),
        "Boulangerie X Fact"
    );
    assert_eq!(
        normalize(Some("CB BOULANGERIE X 123456******7"), None),
        "Boulangerie X"
    );
    assert_eq!(
        normalize(
            None,
            Some(
                "CB SumUp *NB SRL   FACT 111026                                                  123456******7"
            )
        ),
        "Nb Srl Fact"
    );
    assert_eq!(
        normalize(
            None,
            Some("  CB SumUp *NB SRL   FACT 111026\n123456******7")
        ),
        "Nb Srl Fact"
    );
    assert_eq!(
        normalize(Some("CB SumUp *NB SRL 123456******7"), None),
        "Nb Srl"
    );
    assert_eq!(
        normalize(None, Some("CB BOULANGERIE X 456******9")),
        "Boulangerie X"
    );
    assert_eq!(
        normalize(Some("CB BOULANGERIE X 1234********5678"), None),
        "Boulangerie X"
    );
    assert_eq!(
        normalize(Some("123456******7 PAYPAL *SPOTIFY 4357"), None),
        "Spotify"
    );
    assert_eq!(
        normalize(Some("PAYPAL *SPOTIFY 123456******7"), None),
        "Spotify"
    );
    assert_eq!(
        normalize(Some("CB BOULANGERIE X 123456****** PARIS"), None),
        "Boulangerie X Paris"
    );
    assert_eq!(
        normalize(Some("CB BOULANGERIE X 1234 56** **** 7890"), None),
        "Boulangerie X"
    );
    assert_eq!(
        normalize(Some("CB SUMUP *3M FRANCE 123456******7"), None),
        "3m France"
    );
    assert_eq!(
        normalize(Some("CB BOULANGERIE 123456****** 01/02"), None),
        "Boulangerie"
    );
    assert_eq!(normalize(Some("123456******7"), None), "123456******7");

    // Guards against regressions on other asterisk shapes.
    assert_eq!(
        normalize(Some("FACTURE CARTE DU 31/05/26 ****1234"), None),
        "Facture Carte Du 31/05/26 ****1234"
    );
    assert_eq!(normalize(Some("Top-up by *6960"), None), "Top-up By *6960");
}

#[test]
fn strips_x_masked_card_numbers_and_parentheses() {
    assert_eq!(
        normalize(Some("ACME PARIS CARTE 1234XXXXXXXX5678"), None),
        "Acme Paris"
    );
    assert_eq!(
        normalize(Some("ACME CB NO. 1234********5678"), None),
        "Acme"
    );
    assert_eq!(
        normalize(Some("ACME CARTE NO 1234XXXXXXXX5678"), None),
        "Acme"
    );
    assert_eq!(normalize(Some("ACME CB1234********5678"), None), "Acme");
    assert_eq!(
        normalize(Some("ACME LYON CARTE 1234xxxx"), None),
        "Acme Lyon"
    );
    assert_eq!(normalize(Some("ACME 1234 xxxx xxxx 5678"), None), "Acme");
    assert_eq!(normalize(Some("ACME 1234 xxxx1234"), None), "Acme");
    assert_eq!(normalize(Some("ACME 1234 **** **** 5678"), None), "Acme");
    assert_eq!(normalize(Some("ACME (1234 **** **** 5678)"), None), "Acme");
    assert_eq!(normalize(Some("ACME [1234 xxxx xxxx 5678]"), None), "Acme");
    assert_eq!(
        normalize(Some("CB BOULANGERIE 1234 56xx xxxx 7890"), None),
        "Boulangerie"
    );
    assert_eq!(
        normalize(Some("1234xxxxxxxx5678 FRA 2,13EUR"), None),
        "Fra 2,13eur"
    );
    // Single-token masked card still falls back rather than returning empty.
    assert_eq!(
        normalize(Some("1234xxxxxxxx5678"), None),
        "1234xxxxxxxx5678"
    );
    // Guards against false positives on short XX codes, letters glued after xxxx, and 2-digit tokens.
    assert_eq!(normalize(Some("STUDIO 20XX"), None), "Studio 20xx");
    assert_eq!(normalize(Some("REF 12xxxxABC"), None), "Ref 12xxxxabc");
    assert_eq!(
        normalize(Some("CB CARREFOUR PARIS 12 XXXX1234"), None),
        "Carrefour Paris 12 Xxxx1234"
    );
    assert_eq!(
        normalize(Some("FACTURE CARTE DU 31/05/26 xxxx1234"), None),
        "Du Xxxx1234"
    );
    assert_eq!(
        normalize(Some("ACME 31/05/2026 xxxx1234"), None),
        "Acme Xxxx1234"
    );
    assert_eq!(
        normalize(Some("ACME 31.05.2026 xxxx1234"), None),
        "Acme Xxxx1234"
    );

    // Parentheses and brackets are stripped cleanly for both display and brand lookup.
    assert_eq!(normalize(Some("Free (mobile)"), None), "Free Mobile");
    assert_eq!(normalize(Some("AMAZON [FR]"), None), "Amazon Fr");
    assert_eq!(match_key("Free (mobile)"), "free mobile");
    assert_eq!(match_key("(Spotify)"), "spotify");
}

#[test]
fn strips_glued_lemonway_prefix_from_first_word_only() {
    let normalized = normalize(Some("CARTE 07/11/26 LMWSNCF CONNECT CB"), None);
    assert_eq!(normalized, "Sncf Connect Cb");
    assert_eq!(normalize(Some("LMWABC"), None), "Abc");
    assert_eq!(normalize(Some("LMWÉCOLE"), None), "École");
    assert_eq!(
        normalize(Some("carte 07/11/26 lmwsncf connect cb"), None),
        "Sncf Connect Cb"
    );

    // Guards against false positives.
    assert_eq!(normalize(Some("LMW"), None), "Lmw");
    assert_eq!(normalize(Some("LMW PARIS"), None), "Lmw Paris");
    assert_eq!(normalize(Some("LMWAB"), None), "Lmwab");
    assert_eq!(normalize(Some("LMWAB PARIS"), None), "Lmwab Paris");
    assert_eq!(normalize(Some("LMWAB1"), None), "Lmwab1");
    assert_eq!(normalize(Some("LMW123"), None), "Lmw123");
    assert_eq!(normalize(Some("PARIS LMWSNCF"), None), "Paris Lmwsncf");
    assert_eq!(normalize(Some("ALMWCARREFOUR"), None), "Almwcarrefour");
    assert_eq!(normalize(Some("ABÉ"), None), "Abé");
}

#[test]
fn strips_leading_transaction_noise_card_refs_and_dates() {
    assert_eq!(
        normalize(Some("CB CARREFOUR MARKET PARIS 12 01/02"), None),
        "Carrefour Market Paris 12"
    );
    assert_eq!(normalize(Some("CARTE 12/06 AUCHAN 4521"), None), "Auchan");
    assert_eq!(
        normalize(Some("MCDONALD'S 1234 PARIS"), None),
        "Mcdonalds Paris"
    );
}

#[test]
fn strips_sepa_transfer_prefix_from_description_when_no_counterparty() {
    assert_eq!(
        normalize(Some(""), Some("VIR SEPA SALAIRE ACME")),
        "Salaire Acme"
    );
    assert_eq!(
        normalize(None, Some("PRLV SEPA NETFLIX.COM")),
        "Netflix.com"
    );
}

#[test]
fn the_payee_of_a_bank_order_stops_at_its_first_reference() {
    for (text, expected) in [
        (
            "PRLV SEPA EXAMPLE TELECOM FR26100000000001",
            "Example Telecom",
        ),
        (
            "PRLV SEPA EXAMPLE TELECOM EXAMPLE TELE 04xxxxx000",
            "Example Telecom",
        ),
        ("VIR SEPA O2 STUDIO 54 Réf ABCDEF", "O2 Studio 54"),
        ("VIREMENT CANAL+ 08/2026", "Canal+"),
        ("prelevement sepa REFLET RUMBA RUM X", "Reflet Rumba"),
    ] {
        assert_eq!(order_payee(text).as_deref(), Some(expected), "{text}");
    }
    // A card label keeps its digits, and references alone name nobody.
    for text in [
        "CB STORE 24 PARIS X1234",
        "NETFLIX 123456",
        "VIR SEPA 123456 ACME",
        "",
    ] {
        assert_eq!(order_payee(text), None, "{text}");
    }
}

#[test]
fn prefers_counterparty_over_description_and_falls_back_when_blank() {
    assert_eq!(
        normalize(Some("CARREFOUR"), Some("CB CARREFOUR PARIS")),
        "Carrefour"
    );
    assert_eq!(normalize(None, None), "");
    assert_eq!(normalize(Some("   "), Some("  ")), "");
}

#[test]
fn never_returns_empty_when_input_has_content_even_if_all_noise() {
    assert_eq!(normalize(Some("123456"), None), "123456");
}

#[test]
fn ascii_only_classes_match_java() {
    // Java's \b and \d are ASCII-only: a word boundary sits between "é" and "123", and
    // Arabic-Indic digits are not digits.
    assert_eq!(normalize(Some("CAFÉ123 X"), None), "Café X");
    assert_eq!(normalize(Some("CAFE ١٢٣٤"), None), "Cafe ١٢٣٤");
    // CASE_INSENSITIVE without UNICODE_CASE: the long s does not match "s" of "sepa".
    assert_eq!(normalize(Some("PRLV ſEPA X"), None), "Sepa X");
}

#[test]
fn match_key_is_lower_case_accent_free_and_apostrophe_stripped() {
    assert_eq!(match_key("Café Crème"), "cafe creme");
    assert_eq!(match_key("E.Leclerc"), "e.leclerc");
    assert_eq!(match_key("O'Tacos"), "otacos");
    assert_eq!(match_key("  Spotify  "), "spotify");
    assert_eq!(match_key(""), "");
}

#[test]
fn match_key_folds_latin_extended_a_and_keeps_undecomposable_letters() {
    assert_eq!(match_key("ŁÓDŹ Œuvre Straße"), "łodz œuvre straße");
    assert_eq!(match_key("Intermarché"), "intermarche");
    assert_eq!(match_key("Cafe\u{301}"), "cafe");
}

fn brand(id: i64, slug: &str, category_slug: &str) -> MerchantBrand {
    MerchantBrand {
        id,
        slug: slug.to_owned(),
        display_name: slug.to_owned(),
        default_category_slug: category_slug.to_owned(),
        color: None,
        monogram: None,
        logo_domain: None,
    }
}

fn alias(id: i64, brand_id: i64, pattern: &str, match_type: AliasMatchType) -> MerchantAlias {
    MerchantAlias {
        id,
        brand_id,
        pattern: pattern.to_owned(),
        match_type,
    }
}

fn kb() -> KnowledgeBase {
    KnowledgeBase::new(
        vec![
            brand(1, "carrefour", "courses"),
            brand(2, "uber", "transport"),
            brand(3, "uber-eats", "restaurants"),
            brand(4, "leclerc", "courses"),
        ],
        vec![
            alias(1, 1, "carrefour", AliasMatchType::Word),
            alias(2, 2, "uber", AliasMatchType::Word),
            alias(3, 3, "uber eats", AliasMatchType::Phrase),
            alias(4, 4, "leclerc", AliasMatchType::Word),
        ],
    )
}

fn slug(kb: &KnowledgeBase, key: &str) -> Option<String> {
    kb.find_match(key).map(|b| b.slug.clone())
}

#[test]
fn matches_single_word_against_any_token() {
    assert_eq!(
        slug(&kb(), "carrefour market paris 12").as_deref(),
        Some("carrefour")
    );
}

#[test]
fn splits_on_dots_so_dotted_brands_tokenize() {
    assert_eq!(slug(&kb(), "e.leclerc").as_deref(), Some("leclerc"));
}

#[test]
fn phrase_alias_outranks_parent_word_alias() {
    let kb = kb();
    assert_eq!(slug(&kb, "uber eats paris").as_deref(), Some("uber-eats"));
    assert_eq!(slug(&kb, "uber trip 12 34").as_deref(), Some("uber"));
}

#[test]
fn respects_word_boundaries() {
    let kb = kb();
    assert_eq!(slug(&kb, "ubered services"), None);
    assert_eq!(slug(&kb, "super uber eatsy").as_deref(), Some("uber"));
}

#[test]
fn returns_empty_for_unknown_or_blank() {
    let kb = kb();
    assert_eq!(slug(&kb, "boulangerie dupont"), None);
    assert_eq!(slug(&kb, ""), None);
    assert_eq!(slug(&kb, "   "), None);
}

#[test]
fn find_by_id_resolves_loaded_brands() {
    let kb = kb();
    assert_eq!(kb.find_by_id(2).map(|b| b.slug.as_str()), Some("uber"));
    assert!(kb.find_by_id(999).is_none());
    assert_eq!(kb.brand_count(), 4);
}

#[test]
fn longest_phrase_wins_and_first_word_alias_is_kept_and_orphans_skipped() {
    let kb = KnowledgeBase::new(
        vec![
            brand(1, "amazon", "shopping"),
            brand(2, "amazon-prime", "abonnements"),
        ],
        vec![
            alias(1, 1, "amazon", AliasMatchType::Phrase),
            alias(2, 2, "amazon prime", AliasMatchType::Phrase),
            alias(3, 1, "amzn", AliasMatchType::Word),
            alias(4, 2, "amzn", AliasMatchType::Word),
            alias(5, 99, "ghost", AliasMatchType::Word),
        ],
    );
    assert_eq!(
        slug(&kb, "amazon prime fr").as_deref(),
        Some("amazon-prime")
    );
    assert_eq!(slug(&kb, "amazon fr").as_deref(), Some("amazon"));
    assert_eq!(slug(&kb, "amzn mktp").as_deref(), Some("amazon"));
    assert_eq!(slug(&kb, "ghost"), None);
}

#[tokio::test]
async fn loads_the_seeded_knowledge_base() {
    let app = TestApp::with_admin().await;
    let kb = KnowledgeBase::load(&app.state.db).await.expect("load");
    assert!(kb.brand_count() >= 100);
    let resolve = |counterparty: &str| {
        let key = match_key(&normalize(Some(counterparty), None));
        kb.find_match(&key)
            .map(|b| (b.slug.clone(), b.default_category_slug.clone()))
    };
    assert_eq!(
        resolve("CB CARREFOUR MARKET PARIS 12 01/02"),
        Some(("carrefour".into(), "courses".into()))
    );
    assert_eq!(
        resolve("UBER EATS PARIS"),
        Some(("uber-eats".into(), "restaurants".into()))
    );
    assert_eq!(
        resolve("UBER TRIP 1234"),
        Some(("uber".into(), "transport".into()))
    );
    assert_eq!(
        resolve("CARTE 12/06 E.LECLERC 4521"),
        Some(("leclerc".into(), "courses".into()))
    );
    assert_eq!(
        resolve("PRLV SEPA NETFLIX.COM"),
        Some(("netflix".into(), "abonnements".into()))
    );
    assert_eq!(
        resolve("Free (mobile)"),
        Some(("free".into(), "factures".into()))
    );
    assert_eq!(
        kb.find_match(&match_key("Free (mobile)"))
            .map(|b| b.slug.as_str()),
        Some("free")
    );
    assert_eq!(
        resolve("CARTE 07/11/26 LMWSNCF CONNECT CB"),
        Some(("sncf".into(), "transport".into()))
    );
    assert_eq!(
        resolve("CB CARREFOUR MARKET   FACT 300926\n123456******7"),
        Some(("carrefour".into(), "courses".into()))
    );
    assert_eq!(
        resolve("CB PAYPAL *SPOTIFY   FACT 111026\n123456******7"),
        Some(("spotify".into(), "abonnements".into()))
    );
    assert_eq!(resolve("BOULANGERIE DUPONT"), None);
}
