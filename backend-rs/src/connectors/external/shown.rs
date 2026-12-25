//! What the app is shown of a manifest: the fields it builds the sign-in form from, and nothing
//! else. A projection written out field by field, so that a field added to the manifest later
//! reaches a browser only once it is listed here.

use serde::Serialize;

use super::manifest::{Field, FieldOption, Localized, Manifest, SecondFactor};

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown<'a> {
    name: &'a str,
    description: Option<Text<'a>>,
    category: &'a str,
    keywords: Option<&'a [String]>,
    color: Option<&'a str>,
    /// That there is a logo to load from Picsou, and whether it has a dark variant: never its
    /// bytes, which the list would carry for every connector on every read.
    logo: Option<ShownLogo>,
    login: Form<'a>,
    capabilities: Capabilities,
    complete_seconds: u32,
}

#[derive(Debug, Serialize)]
struct ShownLogo {
    dark: bool,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
struct Text<'a> {
    en: &'a str,
    fr: Option<&'a str>,
    de: Option<&'a str>,
    es: Option<&'a str>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Form<'a> {
    notice: Option<Text<'a>>,
    fields: Vec<FormField<'a>>,
    second_factors: Vec<Factor<'a>>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FormField<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    label: Text<'a>,
    hint: Option<Text<'a>>,
    required: Option<bool>,
    min_length: Option<u32>,
    max_length: Option<u32>,
    options: Option<Vec<Choice<'a>>>,
}

#[derive(Debug, Serialize)]
struct Choice<'a> {
    value: &'a str,
    label: Text<'a>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
struct Factor<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    label: Text<'a>,
    hint: Option<Text<'a>>,
    length: Option<u32>,
    numeric: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    transactions: bool,
    logout: bool,
    unattended_sync: bool,
}

fn text(text: &Localized) -> Text<'_> {
    Text {
        en: &text.en,
        fr: text.fr.as_deref(),
        de: text.de.as_deref(),
        es: text.es.as_deref(),
    }
}

fn field(field: &Field) -> FormField<'_> {
    FormField {
        id: &field.id,
        kind: &field.field_type,
        label: text(&field.label),
        hint: field.hint.as_ref().map(text),
        required: field.required,
        min_length: field.min_length,
        max_length: field.max_length,
        options: field
            .options
            .as_ref()
            .map(|options| options.iter().map(choice).collect()),
    }
}

fn choice(option: &FieldOption) -> Choice<'_> {
    Choice {
        value: &option.value,
        label: text(&option.label),
    }
}

fn factor(factor: &SecondFactor) -> Factor<'_> {
    Factor {
        id: &factor.id,
        kind: &factor.factor_type,
        label: text(&factor.label),
        hint: factor.hint.as_ref().map(text),
        length: factor.length,
        numeric: factor.numeric,
    }
}

impl Manifest {
    /// What the app shows of this connector.
    pub fn shown(&self) -> Shown<'_> {
        let factors = self.login.second_factors.as_deref().unwrap_or_default();
        Shown {
            name: &self.name,
            description: self.description.as_ref().map(text),
            category: &self.category,
            keywords: self.keywords.as_deref(),
            color: self.color.as_deref(),
            logo: self.logo.as_ref().map(|_| ShownLogo {
                dark: self.logo_dark.is_some(),
            }),
            login: Form {
                notice: self.login.notice.as_ref().map(text),
                fields: self.login.fields.iter().map(field).collect(),
                second_factors: factors.iter().map(factor).collect(),
            },
            capabilities: Capabilities {
                transactions: self.brings_transactions(),
                logout: self.can_logout(),
                unattended_sync: self.syncs_unattended(),
            },
            complete_seconds: self.complete_seconds(),
        }
    }
}
