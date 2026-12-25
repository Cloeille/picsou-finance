//! Whose accounts a snapshot writes: the fence of a write, and the rules a sender outside
//! Picsou is named by.

use std::sync::LazyLock;

use regex::Regex;

use super::validate::{Found, Refusal};
use crate::ledger::providers::{self, PUSHED_ACCOUNT_PREFIX};

/// A source id is part of the stored account key `ext_<source>_<account id>`: it has no
/// underscore, so the key reads one way only.
static SOURCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[a-z][a-z0-9-]{1,23}$").expect("regex"));
/// `account.provider` is a VARCHAR(100).
const PROVIDER_MAX: usize = 100;

/// Whether `id` can name a source: it is part of stored keys and of configuration.
pub fn is_source_id(id: &str) -> bool {
    SOURCE.is_match(id)
}

/// The source an account was written for, read from its stored key (`ext_<source>_<id>`): the
/// id of an external connector, or the name a script gave its pushes. None for any other account.
pub fn source_of(external_account_id: &str) -> Option<&str> {
    let (source, _) = external_account_id
        .strip_prefix(PUSHED_ACCOUNT_PREFIX)?
        .split_once('_')?;
    is_source_id(source).then_some(source)
}

/// Whether a character is seen: neither a control nor one that hides, turns or leaves blank the
/// text around it (zero width, direction, fillers), with which a name could look like another.
fn is_shown(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
}

/// What joins the letters of some scripts and the parts of an emoji, or picks the emoji's colour:
/// unseen, but a script's name may need one.
const JOINERS: [char; 3] = ['\u{200c}', '\u{200d}', '\u{fe0f}'];

/// Whether a text a source gives to be shown may hold the character.
pub fn is_printable(c: char) -> bool {
    is_shown(c) || JOINERS.contains(&c)
}

/// A name as it reads: without what joins, every blank a plain space.
fn as_read(name: &str) -> String {
    let seen = name.replace(JOINERS, "");
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether nothing of a text is seen.
pub fn is_blank(text: &str) -> bool {
    as_read(text).is_empty()
}

/// The colour of a new account whose source gives none.
const COLOR: &str = "#6b7280";

/// Whose accounts a snapshot writes. A sender outside Picsou gets it from [`ExternalSource`];
/// a built-in connector names its own prefix and provider.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub member_id: i64,
    /// What the external id of every account of the source starts with (`ext_<source>_`): the
    /// fence of the write, which reads and writes no account outside it.
    pub id_prefix: &'a str,
    /// The source's display name, stored as `account.provider`.
    pub provider: &'a str,
    /// The colour an account is created with; one that exists keeps its own.
    pub color: &'a str,
}

impl Target<'_> {
    /// The stored key of the source's account `id`.
    pub fn account_key(&self, id: &str) -> String {
        format!("{}{id}", self.id_prefix)
    }

    /// What the codes of the unlisted lines of an account are derived from: its stored key and
    /// its member, since two members may read the same source, account and position ids alike.
    pub fn line_scope(&self, account_key: &str) -> String {
        format!("{}/{account_key}", self.member_id)
    }
}

/// Who a snapshot comes from when its sender is outside Picsou: a script through the hook, or
/// an external connector. Built from the sender's own words, so the same rules bind them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSource {
    id_prefix: String,
    provider: String,
    color: String,
}

impl ExternalSource {
    /// `source` and `provider` as the envelope gives them, or the fields that break the rules.
    pub fn new(source: &str, provider: &str) -> Result<Self, Refusal> {
        let mut found = Found::default();
        if !is_source_id(source) {
            found.add(
                "source".to_owned(),
                "must be 2 to 24 lowercase letters, digits or dashes, starting with a letter",
            );
        }
        let name = provider.trim();
        let read = as_read(name);
        if is_blank(name)
            || name.encode_utf16().count() > PROVIDER_MAX
            || !name.chars().all(is_printable)
        {
            found.add(
                "provider".to_owned(),
                format!("must be 1 to {PROVIDER_MAX} printable characters"),
            );
        } else if providers::is_built_in_name(&read) {
            // Built-in code still finds accounts by this name alone: an account carrying it
            // would be written to, restored or valued as one of that connector's.
            found.add(
                "provider".to_owned(),
                "must not be the name of a built-in connector",
            );
        }
        if !found.0.is_empty() {
            return Err(Refusal::Invalid(found.0));
        }
        Ok(Self {
            id_prefix: format!("{PUSHED_ACCOUNT_PREFIX}{source}_"),
            provider: name.to_owned(),
            color: COLOR.to_owned(),
        })
    }

    /// The colour the source gives its new accounts, `#rrggbb`, when it has one.
    pub fn with_color(mut self, color: Option<&str>) -> Self {
        if let Some(color) = color {
            color.clone_into(&mut self.color);
        }
        self
    }

    /// The source's accounts for one member: the only ones its snapshots read and write.
    pub fn target(&self, member_id: i64) -> Target<'_> {
        Target {
            member_id,
            id_prefix: &self.id_prefix,
            provider: &self.provider,
            color: &self.color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_of_an_account_is_read_from_its_key_alone() {
        assert_eq!(source_of("ext_my-club_portfolio"), Some("my-club"));
        // The account's own id may hold underscores: the source has none.
        assert_eq!(source_of("ext_my-club_wallet_2"), Some("my-club"));
        for other in [
            "premiere_brique_1",
            "ext_",
            "ext_my-club",
            "ext_My-Club_1",
            "ext__1",
        ] {
            assert_eq!(source_of(other), None, "{other}");
        }
    }

    #[test]
    fn an_external_source_keeps_its_own_prefix_and_never_a_built_in_name() {
        let source = ExternalSource::new("my-club", " My Club ").expect("a source");
        let target = source.target(7);
        assert_eq!(
            (target.id_prefix, target.provider),
            ("ext_my-club_", "My Club")
        );
        assert_eq!(target.color, COLOR);
        // A composed emoji holds a joiner.
        let family = "Club \u{1f469}\u{200d}\u{1f467}";
        let source = ExternalSource::new("my-club", family).expect("a source");
        let source = source.with_color(Some("#0f766e"));
        let target = source.target(7);
        assert_eq!((target.provider, target.color), (family, "#0f766e"));
        for (id, provider, field) in [
            ("My_Club", "My Club", "source"),
            ("a", "My Club", "source"),
            ("my-club", "  ", "provider"),
            ("my-club", " trade REPUBLIC ", "provider"),
            ("my-club", "Revolut", "provider"),
            ("my-club", "Trade\u{200b} Republic", "provider"),
            ("my-club", "\u{202e}My Club", "provider"),
            ("my-club", "Trade Republic\u{61c}", "provider"),
            ("my-club", "Trade\u{200d} Republic", "provider"),
            ("my-club", "\u{200d}", "provider"),
            ("my-club", "Trade\u{a0}Republic", "provider"),
            ("my-club", "Trade\u{fe0f}  Republic", "provider"),
            ("my-club", "My\u{3164}Club", "provider"),
        ] {
            let Err(Refusal::Invalid(errors)) = ExternalSource::new(id, provider) else {
                panic!("accepted: {id} / {provider}");
            };
            assert!(errors.contains_key(field), "{errors:?}");
        }
    }
}
