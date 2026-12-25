//! Request-body and path extractors that fail like Spring MVC: 415 for a non-JSON body,
//! 400 "Failed to read request" for unreadable JSON, 422 with the errors map for bean
//! validation, 400 "Failed to convert ..." for a path variable of the wrong type.

use axum::extract::rejection::PathRejection;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::header;
use axum::http::request::Parts;
use bytes::Bytes;
use http::StatusCode;
use serde::de::DeserializeOwned;

use crate::error::{AppError, FieldErrors};

/// Bean validation of a request body. Messages are Hibernate Validator's English defaults
/// unless the Java DTO sets its own.
pub trait Validate {
    fn validate(&self, errors: &mut Errors);
}

/// An RFC 9110 quality value ("0.8") in thousandths, without floating point.
fn quality_millis(q: &str) -> u32 {
    let (whole, fraction) = q.trim().split_once('.').unwrap_or((q.trim(), ""));
    let digits: String = fraction.chars().chain("000".chars()).take(3).collect();
    whole.parse::<u32>().unwrap_or(0) * 1000 + digits.parse::<u32>().unwrap_or(0)
}

/// The language of Hibernate Validator's default messages, from Accept-Language as Spring's
/// LocaleResolver picks it. Messages a DTO sets itself are never translated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    English,
    French,
}

impl Lang {
    /// The preferred language: the highest q value, the first one on a tie.
    pub fn from_accept_language(header: Option<&str>) -> Self {
        let Some(header) = header else {
            return Self::English;
        };
        let mut best: Option<(&str, u32)> = None;
        for part in header.split(',') {
            let mut pieces = part.split(';');
            let tag = pieces.next().unwrap_or_default().trim();
            let q = pieces
                .find_map(|p| p.trim().strip_prefix("q="))
                .map(quality_millis)
                .unwrap_or(1000);
            if !tag.is_empty() && best.is_none_or(|(_, bq)| q > bq) {
                best = Some((tag, q));
            }
        }
        match best {
            Some((tag, _))
                if tag
                    .split(['-', '_'])
                    .next()
                    .is_some_and(|l| l.eq_ignore_ascii_case("fr")) =>
            {
                Self::French
            }
            _ => Self::English,
        }
    }
}

/// Collects field errors; the first error of a field wins, as the Java handler merges them.
#[derive(Debug, Default)]
pub struct Errors {
    errors: FieldErrors,
    lang: Lang,
}

impl Errors {
    pub fn new(lang: Lang) -> Self {
        Self {
            errors: FieldErrors::new(),
            lang,
        }
    }

    /// A Hibernate Validator default message in the request language.
    pub fn default_message(&self, english: &str, french: &str) -> String {
        match self.lang {
            Lang::English => english.to_owned(),
            Lang::French => french.to_owned(),
        }
    }

    pub fn add(&mut self, field: &str, message: impl Into<String>) {
        self.errors
            .entry(field.to_owned())
            .or_insert_with(|| message.into());
    }

    /// @NotEmpty on a collection.
    pub fn not_empty<T>(&mut self, field: &str, value: Option<&[T]>) -> &mut Self {
        if value.is_none_or(<[T]>::is_empty) {
            let message = self.default_message("must not be empty", "ne doit pas être vide");
            self.add(field, message);
        }
        self
    }

    /// The language default messages are written in, for a constraint without a helper here.
    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn has(&self, field: &str) -> bool {
        self.errors.contains_key(field)
    }

    /// @NotBlank
    pub fn not_blank(&mut self, field: &str, value: Option<&str>) -> &mut Self {
        if value.is_none_or(|v| v.trim().is_empty()) {
            let message = self.default_message("must not be blank", "ne doit pas être vide");
            self.add(field, message);
        }
        self
    }

    /// @NotNull
    pub fn not_null<T>(&mut self, field: &str, value: Option<&T>) -> &mut Self {
        if value.is_none() {
            let message = self.default_message("must not be null", "ne doit pas être nul");
            self.add(field, message);
        }
        self
    }

    /// @Size on a string, counted in UTF-16 units like Java; null is valid.
    pub fn size(&mut self, field: &str, value: Option<&str>, min: usize, max: usize) -> &mut Self {
        if let Some(v) = value {
            let len = v.encode_utf16().count();
            if len < min || len > max {
                let message = self.default_message(
                    &format!("size must be between {min} and {max}"),
                    &format!("la taille doit être comprise entre {min} et {max}"),
                );
                self.add(field, message);
            }
        }
        self
    }

    /// @Pattern with a message; null is valid. The regex must match the whole value.
    pub fn pattern(
        &mut self,
        field: &str,
        value: Option<&str>,
        regex: &regex::Regex,
        message: &str,
    ) -> &mut Self {
        if let Some(v) = value
            && !regex.is_match(v)
        {
            self.add(field, message);
        }
        self
    }

    /// @Min on an integer; null is valid.
    pub fn min(&mut self, field: &str, value: Option<i64>, min: i64) -> &mut Self {
        if value.is_some_and(|v| v < min) {
            let message = self.default_message(
                &format!("must be greater than or equal to {min}"),
                &format!("doit être supérieur ou égal à {min}"),
            );
            self.add(field, message);
        }
        self
    }

    /// @Max on an integer; null is valid.
    pub fn max(&mut self, field: &str, value: Option<i64>, max: i64) -> &mut Self {
        if value.is_some_and(|v| v > max) {
            let message = self.default_message(
                &format!("must be less than or equal to {max}"),
                &format!("doit être inférieur ou égal à {max}"),
            );
            self.add(field, message);
        }
        self
    }

    /// @PositiveOrZero on a number; null is valid.
    pub fn positive_or_zero(
        &mut self,
        field: &str,
        value: Option<&rust_decimal::Decimal>,
    ) -> &mut Self {
        if value.is_some_and(|v| v.is_sign_negative() && !v.is_zero()) {
            let message = self.default_message(
                "must be greater than or equal to 0",
                "doit être supérieur ou égal à 0",
            );
            self.add(field, message);
        }
        self
    }

    /// @Pattern without a message: Hibernate Validator's default, quoting `regexp` as declared.
    pub fn pattern_default(
        &mut self,
        field: &str,
        value: Option<&str>,
        regex: &regex::Regex,
        regexp: &str,
    ) -> &mut Self {
        if let Some(v) = value
            && !regex.is_match(v)
        {
            let message = self.default_message(
                &format!("must match \"{regexp}\""),
                &format!("doit correspondre à \"{regexp}\""),
            );
            self.add(field, message);
        }
        self
    }

    /// @AssertTrue
    pub fn assert_true(&mut self, field: &str, value: bool) -> &mut Self {
        if !value {
            let message = self.default_message("must be true", "doit être vrai");
            self.add(field, message);
        }
        self
    }

    pub fn into_result(self) -> Result<(), AppError> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(AppError::Validation(self.errors))
        }
    }
}

/// A JSON request body, parsed with Jackson's leniency (unknown fields ignored) and validated.
#[derive(Debug, Clone)]
pub struct Json<T>(pub T);

fn is_json(content_type: &str) -> bool {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    essence == "application/json"
        || (essence.starts_with("application/") && essence.ends_with("+json"))
}

/// The bytes of a JSON body: 415 for another content type, 413 over the route's limit.
async fn read_body<S: Send + Sync>(request: Request, state: &S) -> Result<Bytes, AppError> {
    let raw_content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let content_type = raw_content_type
        .as_deref()
        .unwrap_or("application/octet-stream");
    if !is_json(content_type) {
        // Spring Boot's CharacterEncodingFilter sets UTF-8 on ServletRequest so
        // ServletServerHttpRequest attaches `;charset=UTF-8` to an explicit Content-Type without one.
        let reported = match raw_content_type {
            Some(ct) if !ct.to_ascii_lowercase().contains("charset") => {
                format!("{ct};charset=UTF-8")
            }
            Some(ct) => ct,
            None => "application/octet-stream".to_owned(),
        };
        return Err(AppError::status(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("Content-Type '{reported}' is not supported."),
        ));
    }
    Bytes::from_request(request, state).await.map_err(|err| {
        if err.status() == StatusCode::PAYLOAD_TOO_LARGE {
            AppError::status(StatusCode::PAYLOAD_TOO_LARGE, "Payload too large")
        } else {
            AppError::BadRequest("Failed to read request".into())
        }
    })
}

/// Parses a JSON body as a @RequestBody would, without validation.
pub async fn read_json<T: DeserializeOwned, S: Send + Sync>(
    request: Request,
    state: &S,
) -> Result<T, AppError> {
    let body = read_body(request, state).await?;
    serde_json::from_slice(&body).map_err(|_| AppError::BadRequest("Failed to read request".into()))
}

impl<T, S> FromRequest<S> for Json<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let lang = Lang::from_accept_language(
            request
                .headers()
                .get(header::ACCEPT_LANGUAGE)
                .and_then(|v| v.to_str().ok()),
        );
        let value: T = read_json(request, state).await?;
        let mut errors = Errors::new(lang);
        value.validate(&mut errors);
        errors.into_result()?;
        Ok(Self(value))
    }
}

/// The path segment of the key serde_json gives a number it carries at arbitrary precision.
const NUMBER_SEGMENT: &str = ".$serde_json::private::Number";
/// The longest path and the longest message a refused field answers: serde quotes the name or
/// the value it refused.
const STRICT_TEXT_MAX: usize = 200;

/// A document read with [`parse_strict`], declared with [`strict_body!`](crate::strict_body).
/// It answers with part of what it refused: a body that carries a secret stays on a reader that
/// echoes nothing (`connectors::sidecar::keypad::StrictBody`).
pub trait StrictDocument: DeserializeOwned {}

/// Declares the structs of a strict body: each denies unknown fields and is read from a JSON
/// object only. serde's derive alone also reads a struct from an array, field by field in
/// declaration order, which `deny_unknown_fields` does not stop; the derive here writes the
/// reading as an inherent function (`remote = "Self"`), called for an object and nothing else.
/// Every struct of the body goes through the macro, nested ones included; an enum or a map
/// among its fields keeps serde's own rules.
#[macro_export]
macro_rules! strict_body {
    ($($(#[$meta:meta])* $vis:vis struct $name:ident { $($fields:tt)* })+) => {$(
        #[derive(serde::Deserialize)]
        #[serde(remote = "Self", deny_unknown_fields)]
        $(#[$meta])*
        $vis struct $name { $($fields)* }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<__D: serde::Deserializer<'de>>(
                deserializer: __D,
            ) -> Result<Self, __D::Error> {
                struct __StrictBodyVisitor;
                impl<'de> serde::de::Visitor<'de> for __StrictBodyVisitor {
                    type Value = $name;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("an object")
                    }

                    fn visit_map<__A: serde::de::MapAccess<'de>>(
                        self,
                        map: __A,
                    ) -> Result<$name, __A::Error> {
                        <$name>::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    }
                }
                deserializer.deserialize_map(__StrictBodyVisitor)
            }
        }

        impl $crate::http::json::StrictDocument for $name {}
    )+};
}

/// A JSON document read to the letter: text that is not JSON is a 400, and a field that is
/// unknown, missing or of the wrong type a 422 whose errors map says where (`accounts[0].iban`;
/// the object a missing field belongs to, `body` at the top) and what.
pub fn parse_strict<T: StrictDocument>(body: &[u8]) -> Result<T, AppError> {
    let not_json = || AppError::BadRequest("Failed to read request".into());
    // JSON is UTF-8: checked once here, since a reader that skips a value skips its bytes.
    let text = std::str::from_utf8(body).map_err(|_| not_json())?;
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let parsed = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|error| {
            // The document itself has no segment; its rendering would read as a field's name.
            let path = match error.path().iter().next() {
                Some(_) => error.path().to_string(),
                None => String::new(),
            };
            (path, error.into_inner())
        })
        .and_then(|value: T| match deserializer.end() {
            Ok(()) => Ok(value),
            Err(error) => Err((String::new(), error)),
        });
    parsed.map_err(|(path, error)| {
        // The strict read stops at the first field it refuses, and serde_json reports a number
        // too large for its field as a syntax error: whether the text is JSON at all is asked
        // of a reader that refuses nothing else.
        if serde_json::from_str::<serde::de::IgnoredAny>(text).is_err() {
            return not_json();
        }
        let message = error.to_string();
        // A number travels as a one-key object under serde_json's arbitrary precision: that
        // key is no part of the document, unless it is a field the sender wrote and the
        // contract does not know.
        let path = match path.strip_suffix(NUMBER_SEGMENT) {
            Some(field) if !message.starts_with("unknown field") => field,
            _ => path.as_str(),
        };
        let field = if path.is_empty() { "body" } else { path };
        AppError::Validation(FieldErrors::from([(
            field.chars().take(STRICT_TEXT_MAX).collect(),
            strict_message(&message),
        )]))
    })
}

/// serde's message for a refused field, without what only the code can read: where serde_json
/// stopped (the path says it) and the Rust type it wanted. "expected one of" lists JSON names
/// and is kept.
fn strict_message(message: &str) -> String {
    // The one message that names a type with no "expected" to cut it at.
    if message.starts_with("data did not match any variant") {
        return "does not have the expected shape".to_owned();
    }
    let message = message
        .rfind(" at line ")
        .map_or(message, |end| &message[..end]);
    let message = match message.rsplit_once(", expected ") {
        Some((what, _)) if !what.starts_with("unknown ") => what,
        _ => message,
    };
    message.chars().take(STRICT_TEXT_MAX).collect()
}

/// A JSON request body that is a contract of its own (the snapshot hook): read with
/// [`parse_strict`], where [`Json`] ignores a field it does not know. Its rules are the
/// contract's own, checked by the handler.
#[derive(Debug, Clone)]
pub struct StrictJson<T>(pub T);

impl<T, S> FromRequest<S> for StrictJson<T>
where
    T: StrictDocument,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(parse_strict(&read_body(request, state).await?)?))
    }
}

/// A path variable, rejected like Spring's MethodArgumentTypeMismatchException.
#[derive(Debug, Clone)]
pub struct Path<T>(pub T);

impl<T, S> FromRequestParts<S> for Path<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Path::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(value)) => Ok(Self(value)),
            Err(PathRejection::FailedToDeserializePathParams(e)) => {
                use axum::extract::path::ErrorKind;
                match e.into_kind() {
                    ErrorKind::ParseErrorAtKey { key, value, .. } => Err(AppError::BadRequest(
                        format!("Failed to convert '{key}' with value: '{value}'"),
                    )),
                    ErrorKind::ParseError { value, .. } => {
                        // A single path variable: name it from the matched route.
                        let key = axum::extract::RawPathParams::from_request_parts(parts, state)
                            .await
                            .ok()
                            .and_then(|params| {
                                params
                                    .iter()
                                    .find(|(_, v)| *v == value)
                                    .map(|(k, _)| k.to_owned())
                            });
                        Err(AppError::BadRequest(match key {
                            Some(key) => format!("Failed to convert '{key}' with value: '{value}'"),
                            None => format!("Failed to convert value: '{value}'"),
                        }))
                    }
                    _ => Err(AppError::BadRequest("Failed to read request".into())),
                }
            }
            Err(other) => Err(AppError::internal(other)),
        }
    }
}

/// Jackson maps a JSON null or a missing field of a primitive boolean to false.
pub fn null_as_false<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    use serde::Deserialize;
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(false))
}

/// Tells a field sent as JSON `null` (`Some(None)`) from one left out (`None`): pair it with
/// `#[serde(default)]`, which a plain `Option` cannot do since both read as `None`.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    use serde::Deserialize;
    Ok(Some(Option::<T>::deserialize(deserializer)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    crate::strict_body! {
        #[derive(Debug)]
        #[serde(rename_all = "camelCase")]
        struct Order {
            id: String,
            lines: Vec<Line>,
        }

        #[derive(Debug)]
        struct Line {
            quantity: u32,
            price: Option<Decimal>,
            unit: Option<Unit>,
        }
    }

    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(untagged)]
    enum Unit {
        Pieces(u32),
        Loose(bool),
    }

    /// The errors map of a 422, or the status of anything else.
    fn refusal(body: &str) -> Result<FieldErrors, StatusCode> {
        match parse_strict::<Order>(body.as_bytes()) {
            Err(AppError::Validation(errors)) => Ok(errors),
            Err(other) => Err(other.problem().status),
            Ok(order) => panic!("accepted: {order:?}"),
        }
    }

    #[test]
    fn a_strict_body_is_read_when_every_field_is_known() {
        let order: Order = parse_strict(
            br#"{"id": "a", "lines": [{"quantity": 2, "price": 12.50, "unit": true}]}"#,
        )
        .expect("an order");
        let line = &order.lines[0];
        assert_eq!((order.id.as_str(), line.quantity), ("a", 2));
        assert_eq!(line.price, Some(Decimal::new(1250, 2)));
        assert_eq!(line.unit, Some(Unit::Loose(true)));
    }

    #[test]
    fn an_unknown_missing_or_mistyped_field_is_named_with_its_path() {
        for (body, path, message) in [
            (
                r#"{"id": "a", "lines": [], "note": 1}"#,
                "note",
                "unknown field `note`, expected `id` or `lines`",
            ),
            (
                r#"{"id": "a", "lines": [{"quantity": 2}, {"quantity": 1, "size": "kg"}]}"#,
                "lines[1].size",
                "unknown field `size`, expected one of `quantity`, `price`, `unit`",
            ),
            (r#"{"lines": []}"#, "body", "missing field `id`"),
            // What serde wanted is a Rust type: only what it got is answered.
            (
                r#"{"id": "a", "lines": [{"quantity": "two, expected three"}]}"#,
                "lines[0].quantity",
                "invalid type: string \"two, expected three\"",
            ),
            (
                r#"{"id": "a", "lines": [{"quantity": 1, "unit": "a struct"}]}"#,
                "lines[0].unit",
                "does not have the expected shape",
            ),
        ] {
            let errors = refusal(body).expect(body);
            assert_eq!(
                errors.get(path).map(String::as_str),
                Some(message),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn a_number_too_large_for_its_field_is_named_like_any_other_field() {
        for (field, value) in [("price", "1e40"), ("quantity", "1e400")] {
            let mut line = serde_json::json!({"quantity": 1});
            line[field] = serde_json::from_str(value).expect("a JSON number");
            let body = serde_json::json!({"id": "a", "lines": [line]}).to_string();
            let errors = refusal(&body).expect(&body);
            assert!(
                errors.contains_key(&format!("lines[0].{field}")),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn an_array_is_never_read_as_an_object_field_by_field() {
        for (body, path) in [
            (r#"["a", []]"#, "body"),
            (r#"[]"#, "body"),
            (r#"{"id": "a", "lines": [[2, null, null]]}"#, "lines[0]"),
        ] {
            let errors = refusal(body).expect(body);
            assert_eq!(
                errors.get(path).map(String::as_str),
                Some("invalid type: sequence"),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn a_refusal_quotes_a_bounded_part_of_what_was_sent() {
        let long = "9".repeat(5_000);
        let value = format!(r#"{{"id": "a", "lines": [{{"quantity": "{long}"}}]}}"#);
        let errors = refusal(&value).expect("a refusal");
        assert_eq!(errors["lines[0].quantity"].chars().count(), STRICT_TEXT_MAX);
        let name = format!(r#"{{"id": "a", "lines": [], "{long}": 1}}"#);
        let errors = refusal(&name).expect("a refusal");
        let (path, message) = errors.iter().next().expect("one error");
        assert_eq!(path.chars().count(), STRICT_TEXT_MAX);
        assert_eq!(message.chars().count(), STRICT_TEXT_MAX);
    }

    #[test]
    fn a_field_name_is_answered_as_it_was_sent() {
        for name in ["note.", ".", "$serde_json::private::Number"] {
            let body = format!(r#"{{"id": "a", "lines": [], "{name}": 1}}"#);
            let errors = refusal(&body).expect(&body);
            assert!(errors.contains_key(name), "{errors:?}");
            // In a nested object too, where serde_json's own key for a number would sit.
            let body = format!(r#"{{"id": "a", "lines": [{{"quantity": 1, "{name}": 1}}]}}"#);
            let errors = refusal(&body).expect(&body);
            assert!(
                errors.contains_key(&format!("lines[0].{name}")),
                "{errors:?}"
            );
        }
    }

    crate::strict_body! {
        /// Named like the macro's own generic parameters once were.
        #[derive(Debug)]
        struct A {
            d: D,
        }

        #[derive(Debug)]
        struct D {
            x: u32,
        }
    }

    #[test]
    fn a_body_struct_may_take_any_name() {
        let a: A = parse_strict(br#"{"d": {"x": 7}}"#).expect("a body");
        assert_eq!(a.d.x, 7);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_a_bad_request() {
        let body = b"{\"id\": \"\xff\", \"lines\": []}";
        let status = parse_strict::<Order>(body)
            .err()
            .map(|error| error.problem().status);
        assert_eq!(status, Some(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn text_that_is_not_one_json_document_is_a_bad_request() {
        for body in [
            "",
            r#"{"id": "a", "#,
            r#"{"id": "a", "lines": []} trailing"#,
            // Cut after a field the strict read would refuse: still not a document.
            r#"{"id": "a", "lines": [], "note": 1"#,
            r#"{"id": 1, "lines": [}"#,
        ] {
            assert_eq!(refusal(body), Err(StatusCode::BAD_REQUEST), "{body}");
        }
    }
}
