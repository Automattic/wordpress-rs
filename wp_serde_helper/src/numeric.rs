use serde::{
    Deserialize, Deserializer,
    de::{self, Unexpected},
};
use std::fmt;

/// Deserialize an `i64` from either a number or a string representation.
///
/// Accepts:
/// - Integer values (positive or negative)
/// - String representations of integers (e.g., `"42"`, `"-1"`)
///
/// # Errors
///
/// Returns an error for non-numeric strings, booleans, null, arrays, or objects.
pub fn deserialize_i64_or_string<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_any(DeserializeI64OrStringVisitor)
}

/// Deserialize a `u64` from either a number or a string representation.
///
/// Accepts:
/// - Unsigned integer values
/// - String representations of unsigned integers (e.g., `"42"`, `"0"`)
///
/// # Errors
///
/// Returns an error for negative numbers, non-numeric strings, booleans, null, arrays, or objects.
pub fn deserialize_u64_or_string<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_any(DeserializeU64OrStringVisitor)
}

/// Deserialize an `i64` and convert it to a type that implements `From<i64>`.
///
/// This is useful for deserializing into newtype wrappers around `i64`.
///
/// # Errors
///
/// Returns an error for non-numeric strings, booleans, null, arrays, or objects.
pub fn deserialize_i64_or_string_as_t<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: From<i64>,
{
    deserialize_i64_or_string(deserializer).map(Into::into)
}

/// Deserialize a `u64` and convert it to a type that implements `From<u64>`.
///
/// This is useful for deserializing into newtype wrappers around `u64`.
///
/// # Errors
///
/// Returns an error for negative numbers, non-numeric strings, booleans, null,
/// arrays, or objects.
pub fn deserialize_u64_or_string_as_t<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: From<u64>,
{
    deserialize_u64_or_string(deserializer).map(Into::into)
}

/// Deserialize an optional `u64`, treating `false` and `null` as `None`.
///
/// Accepts:
/// - Unsigned integer values → `Some(value)`
/// - Boolean `false` → `None`
/// - `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, negative numbers, strings, arrays, or objects.
pub fn deserialize_u64_or_none<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_any(DeserializeU64OrNoneVisitor)
}

/// Deserialize an optional `u64`, treating `false`, `null`, and `0` as `None`.
///
/// Accepts:
/// - Unsigned integer values > 0 → `Some(value)`
/// - `0` → `None`
/// - Boolean `false` → `None`
/// - `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, negative numbers, strings, arrays, or objects.
pub fn deserialize_u64_or_none_with_zero_as_none<'de, D>(
    deserializer: D,
) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_u64_or_none(deserializer).map(|opt| opt.filter(|&v| v != 0))
}

/// Deserialize an optional `u64` from a string, treating `0` as `None`.
///
/// Accepts:
/// - `"0"` → `None`
/// - `"1"` → `Some(1)`
/// - `0` → `None`
/// - `1` → `Some(1)`
///
/// # Errors
///
/// Returns an error non-strings or negative numbers.
pub fn deserialize_u64_or_none_with_zero_as_none_from_string<'de, D>(
    deserializer: D,
) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_u64_or_string(deserializer).map(|v| if v == 0 { None } else { Some(v) })
}

/// Deserialize an optional `u64` from either a number or a string, treating an
/// empty string and `null` as `None`.
///
/// Some WordPress.com fields are documented as integers but fall back to an
/// empty string when the underlying value is unavailable.
///
/// Accepts:
/// - `123` or `"123"` → `Some(123)`
/// - `""` → `None`
/// - `null` → `None`
///
/// # Errors
///
/// Returns an error for non-numeric strings, negative numbers, booleans,
/// arrays, or objects.
pub fn deserialize_u64_or_string_or_none<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberOrString {
        Number(u64),
        String(String),
    }

    match Option::<NumberOrString>::deserialize(deserializer)? {
        None => Ok(None),
        Some(NumberOrString::Number(number)) => Ok(Some(number)),
        Some(NumberOrString::String(string)) => {
            if string.is_empty() {
                Ok(None)
            } else {
                string.parse().map(Some).map_err(de::Error::custom)
            }
        }
    }
}

/// Deserialize an optional `u64` from either a number or a string and convert
/// it to a type that implements `From<u64>`, treating an empty string and
/// `null` as `None`.
///
/// This is useful for newtype wrappers around `u64`.
///
/// # Errors
///
/// Returns an error for non-numeric strings, negative numbers, booleans,
/// arrays, or objects.
pub fn deserialize_u64_or_string_or_none_as_t<'de, D, T>(
    deserializer: D,
) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: From<u64>,
{
    deserialize_u64_or_string_or_none(deserializer).map(|value| value.map(Into::into))
}

/// Deserialize an optional `u64`, treating `false`, `null`, and negative numbers as `None`.
///
/// Accepts:
/// - Unsigned integer values → `Some(value)`
/// - Negative integer values → `None`
/// - Boolean `false` → `None`
/// - `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, strings, arrays, or objects.
pub fn deserialize_u64_or_none_with_negative_as_none<'de, D>(
    deserializer: D,
) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum U64OrNoneWithNegative {
        Signed(i64),
        Bool(bool),
        Null,
        Other(serde_json::Value),
    }

    match U64OrNoneWithNegative::deserialize(deserializer)? {
        U64OrNoneWithNegative::Signed(v) if v >= 0 => Ok(Some(v as u64)),
        U64OrNoneWithNegative::Signed(_) => Ok(None), // negative
        U64OrNoneWithNegative::Bool(false) => Ok(None),
        U64OrNoneWithNegative::Bool(true) => Err(de::Error::custom(
            "expected u64, false, null, or negative number, got `true`",
        )),
        U64OrNoneWithNegative::Null => Ok(None),
        U64OrNoneWithNegative::Other(v) => Err(de::Error::custom(format!(
            "expected u64, false, null, or negative number, got `{v}`"
        ))),
    }
}

/// Deserialize an optional `u64` from a number or a string, treating negative
/// numbers, an empty string, `false`, and `null` as `None`.
///
/// For values WordPress.com sends as `-1` when there isn't one, such as the site
/// of a Jetpack post's author, and for counts and sizes it sometimes sends as a
/// negative number.
///
/// Accepts:
/// - `123` or `"123"` → `Some(123)`
/// - A negative number, such as `-1` or `"-1"` → `None`
/// - `""`, `false`, or `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, non-numeric strings, fractions, arrays, or
/// objects.
pub fn deserialize_u64_or_string_or_none_with_negative_as_none<'de, D>(
    deserializer: D,
) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Sent {
        Unsigned(u64),
        // Only a negative number gets here: any other is `Unsigned`.
        Signed(i64),
        String(String),
        Bool(bool),
    }

    match Option::<Sent>::deserialize(deserializer)? {
        None | Some(Sent::Bool(false)) => Ok(None),
        Some(Sent::Unsigned(number)) => Ok(Some(number)),
        Some(Sent::Signed(number)) => Ok(u64::try_from(number).ok()),
        Some(Sent::String(string)) if string.is_empty() => Ok(None),
        Some(Sent::String(string)) => string
            .parse::<i64>()
            .map(|number| u64::try_from(number).ok())
            .or_else(|_| string.parse::<u64>().map(Some))
            .map_err(de::Error::custom),
        Some(Sent::Bool(true)) => Err(de::Error::custom(
            "expected a number, a string, `false`, or `null`, got `true`",
        )),
    }
}

/// Deserialize an optional `f64` from a number or a string, treating `false`
/// and `null` as `None`.
///
/// Accepts:
/// - `2.5` or `"2.5"` → `Some(2.5)`
/// - `false` or `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, non-numeric strings, a string that isn't a
/// finite number (such as `"NaN"` or `"inf"`), arrays, or objects.
pub fn deserialize_f64_or_string_or_none<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Sent {
        Number(f64),
        String(String),
        Bool(bool),
    }

    match Option::<Sent>::deserialize(deserializer)? {
        None | Some(Sent::Bool(false)) => Ok(None),
        Some(Sent::Number(number)) => Ok(Some(number)),
        Some(Sent::String(string)) => match string.parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(Some(number)),
            Ok(_) => Err(de::Error::custom(format!(
                "expected a finite number, got `{string}`"
            ))),
            Err(error) => Err(de::Error::custom(error)),
        },
        Some(Sent::Bool(true)) => Err(de::Error::custom(
            "expected a number, a string, `false`, or `null`, got `true`",
        )),
    }
}

struct DeserializeI64OrStringVisitor;

impl de::Visitor<'_> for DeserializeI64OrStringVisitor {
    type Value = i64;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("i64 or a string")
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        i64::try_from(v).map_err(|_| E::invalid_value(Unexpected::Unsigned(v), &self))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(v)
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        v.parse::<i64>()
            .map_err(|_| E::invalid_value(Unexpected::Str(v), &self))
    }
}

struct DeserializeU64OrStringVisitor;

impl de::Visitor<'_> for DeserializeU64OrStringVisitor {
    type Value = u64;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("u64 or a string")
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(v)
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        v.parse::<u64>()
            .map_err(|_| E::invalid_value(Unexpected::Str(v), &self))
    }
}

struct DeserializeU64OrNoneVisitor;

impl de::Visitor<'_> for DeserializeU64OrNoneVisitor {
    type Value = Option<u64>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("u64, false, or null")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if !v {
            Ok(None)
        } else {
            Err(E::invalid_value(Unexpected::Bool(v), &self))
        }
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(Some(v))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(None)
    }
}

/// Deserialize a boolean from either a bool or an integer (0/1).
///
/// Accepts:
/// - Boolean `true` or `false`
/// - Integer `1` → `true`
/// - Integer `0` → `false`
///
/// # Errors
///
/// Returns an error for integers other than 0 or 1, strings, null, arrays, or objects.
pub fn deserialize_bool_or_int<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_any(DeserializeBoolOrIntVisitor)
}

/// Deserialize an `Option<bool>` from either a bool or an integer (0/1).
///
/// Accepts everything [`deserialize_bool_or_int`] does, plus `null`, which
/// reads as `None`. An absent field also reads as `None` on a member carrying
/// `#[serde(default)]`.
///
/// # Errors
///
/// Returns an error for integers other than 0 or 1, strings, arrays, or objects.
pub fn deserialize_optional_bool_or_int<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_option(DeserializeOptionalBoolOrIntVisitor)
}

struct DeserializeOptionalBoolOrIntVisitor;

impl<'de> de::Visitor<'de> for DeserializeOptionalBoolOrIntVisitor {
    type Value = Option<bool>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("bool or integer (0/1)")
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(None)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_bool_or_int(deserializer).map(Some)
    }
}

struct DeserializeBoolOrIntVisitor;

impl de::Visitor<'_> for DeserializeBoolOrIntVisitor {
    type Value = bool;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("bool or integer (0/1)")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(v)
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        match v {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(E::invalid_value(Unexpected::Signed(v), &self)),
        }
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        match v {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(E::invalid_value(Unexpected::Unsigned(v), &self)),
        }
    }
}

/// Deserialize an optional ID the API may send as a number or a string, and as
/// `0`, `"0"`, `""`, `false`, or `null` when there isn't one, converting it to a
/// type that implements `From<u64>`.
///
/// Accepts:
/// - `123` or `"123"` → `Some(123)`
/// - `0`, `"0"`, `""`, `false`, or `null` → `None`
///
/// # Errors
///
/// Returns an error for `true`, negative numbers, non-numeric strings, arrays,
/// or objects.
pub fn deserialize_nonzero_u64_or_string_or_none_as_t<'de, D, T>(
    deserializer: D,
) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: From<u64>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberStringOrFalse {
        Number(u64),
        String(String),
        Bool(bool),
    }

    let id = match Option::<NumberStringOrFalse>::deserialize(deserializer)? {
        None | Some(NumberStringOrFalse::Bool(false)) => None,
        Some(NumberStringOrFalse::Bool(true)) => {
            return Err(de::Error::custom("expected an ID, got `true`"));
        }
        Some(NumberStringOrFalse::Number(number)) => Some(number),
        Some(NumberStringOrFalse::String(string)) if string.is_empty() => None,
        Some(NumberStringOrFalse::String(string)) => {
            Some(string.parse().map_err(de::Error::custom)?)
        }
    };
    Ok(id.filter(|id| *id != 0).map(T::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    struct NonzeroId {
        #[serde(
            default,
            deserialize_with = "deserialize_nonzero_u64_or_string_or_none_as_t"
        )]
        value: Option<u64>,
    }

    #[rstest]
    #[case(r#"{"value": 123}"#, Some(123))]
    #[case(r#"{"value": "123"}"#, Some(123))]
    #[case(r#"{"value": 0}"#, None)]
    #[case(r#"{"value": "0"}"#, None)]
    #[case(r#"{"value": ""}"#, None)]
    #[case(r#"{"value": false}"#, None)]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_nonzero_u64_or_string_or_none_as_t(
        #[case] json: &str,
        #[case] expected: Option<u64>,
    ) {
        let result: NonzeroId = serde_json::from_str(json).expect("it parses");
        assert_eq!(result.value, expected);
    }

    #[rstest]
    #[case(r#"{"value": true}"#)]
    #[case(r#"{"value": -1}"#)]
    #[case(r#"{"value": "abc"}"#)]
    #[case(r#"{"value": {}}"#)]
    fn test_deserialize_nonzero_u64_or_string_or_none_as_t_errors(#[case] json: &str) {
        assert!(serde_json::from_str::<NonzeroId>(json).is_err());
    }

    #[derive(Debug, Deserialize)]
    pub struct Foo {
        #[serde(deserialize_with = "deserialize_i64_or_string")]
        pub bar: i64,
    }

    #[rstest]
    #[case(r#"{"bar": "1"}"#, 1)]
    #[case(r#"{"bar": 1}"#, 1)]
    #[case(r#"{"bar": -1}"#, -1)]
    fn test_deserialize_i64_or_string(#[case] test_case: &str, #[case] expected_result: i64) {
        let foo: Foo = serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, foo.bar);
    }

    #[derive(Debug, Deserialize)]
    pub struct U64OrNone {
        #[serde(deserialize_with = "deserialize_u64_or_none")]
        pub u64: Option<u64>,
    }

    #[rstest]
    #[case(r#"{"u64": 1}"#, Some(1))]
    #[case(r#"{"u64": false}"#, None)]
    #[case(r#"{"u64": null}"#, None)]
    fn test_deserialize_u64_or_none(#[case] test_case: &str, #[case] expected_result: Option<u64>) {
        let u64_or_none: U64OrNone =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, u64_or_none.u64);
    }

    #[rstest]
    #[case(
        r#"{"u64": -1}"#,
        r#"invalid type: integer `-1`, expected u64, false, or null at line 1 column 10"#
    )]
    #[case(
        r#"{"u64": "1"}"#,
        r#"invalid type: string "1", expected u64, false, or null at line 1 column 11"#
    )]
    #[case(
        r#"{"u64": true}"#,
        r#"invalid value: boolean `true`, expected u64, false, or null at line 1 column 12"#
    )]
    fn test_deserialize_u64_or_none_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let u64_or_none: Result<U64OrNone, serde_json::Error> = serde_json::from_str(test_case);
        assert!(u64_or_none.is_err(), "The serializer should emit an error");
        assert_eq!(
            u64_or_none.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct U64OrNoneWithZeroAsNone {
        #[serde(deserialize_with = "deserialize_u64_or_none_with_zero_as_none")]
        pub u64: Option<u64>,
    }

    #[rstest]
    #[case(r#"{"u64": 1}"#, Some(1))]
    #[case(r#"{"u64": false}"#, None)]
    #[case(r#"{"u64": null}"#, None)]
    #[case(r#"{"u64": 0}"#, None)]
    fn test_deserialize_u64_or_none_with_zero_as_none(
        #[case] test_case: &str,
        #[case] expected_result: Option<u64>,
    ) {
        let u64_or_none: U64OrNoneWithZeroAsNone =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, u64_or_none.u64);
    }

    #[rstest]
    #[case(
        r#"{"u64": "1"}"#,
        r#"invalid type: string "1", expected u64, false, or null at line 1 column 11"#
    )]
    #[case(
        r#"{"u64": true}"#,
        r#"invalid value: boolean `true`, expected u64, false, or null at line 1 column 12"#
    )]
    fn test_deserialize_u64_or_none_with_zero_as_none_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let u64_or_none: Result<U64OrNoneWithZeroAsNone, serde_json::Error> =
            serde_json::from_str(test_case);
        assert!(u64_or_none.is_err(), "The serializer should emit an error");
        assert_eq!(
            u64_or_none.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct U64OrNoneWithZeroAsNoneFromString {
        #[serde(deserialize_with = "deserialize_u64_or_none_with_zero_as_none_from_string")]
        pub u64: Option<u64>,
    }

    #[rstest]
    #[case(r#"{"u64": "1"}"#, Some(1))]
    #[case(r#"{"u64": 1}"#, Some(1))]
    #[case(r#"{"u64": "0"}"#, None)]
    #[case(r#"{"u64": 0}"#, None)]
    #[case(r#"{"u64": "42"}"#, Some(42))]
    fn test_deserialize_u64_or_none_with_zero_as_none_from_string(
        #[case] test_case: &str,
        #[case] expected_result: Option<u64>,
    ) {
        let u64_or_none: U64OrNoneWithZeroAsNoneFromString =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, u64_or_none.u64);
    }

    #[rstest]
    #[case(
        r#"{"u64": "abc"}"#,
        r#"invalid value: string "abc", expected u64 or a string at line 1 column 13"#
    )]
    #[case(
        r#"{"u64": "-1"}"#,
        r#"invalid value: string "-1", expected u64 or a string at line 1 column 12"#
    )]
    #[case(
        r#"{"u64": true}"#,
        r#"invalid type: boolean `true`, expected u64 or a string at line 1 column 12"#
    )]
    fn test_deserialize_u64_or_none_with_zero_as_none_from_string_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let u64_or_none: Result<U64OrNoneWithZeroAsNoneFromString, serde_json::Error> =
            serde_json::from_str(test_case);
        assert!(
            u64_or_none.is_err(),
            "The deserializer should emit an error"
        );
        assert_eq!(
            u64_or_none.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct U64OrNoneWithNegativeAsNone {
        #[serde(deserialize_with = "deserialize_u64_or_none_with_negative_as_none")]
        pub u64: Option<u64>,
    }

    #[derive(Debug, Deserialize)]
    struct U64OrStringOrNoneWithNegative {
        #[serde(
            default,
            deserialize_with = "deserialize_u64_or_string_or_none_with_negative_as_none"
        )]
        value: Option<u64>,
    }

    #[rstest]
    #[case(r#"{"value": 7}"#, Some(7))]
    #[case(r#"{"value": "7"}"#, Some(7))]
    #[case(r#"{"value": 0}"#, Some(0))]
    #[case(r#"{"value": -1}"#, None)]
    #[case(r#"{"value": "-1"}"#, None)]
    #[case(r#"{"value": "18446744073709551615"}"#, Some(u64::MAX))]
    #[case(r#"{"value": ""}"#, None)]
    #[case(r#"{"value": false}"#, None)]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_u64_or_string_or_none_with_negative_as_none(
        #[case] json: &str,
        #[case] expected: Option<u64>,
    ) {
        let result: U64OrStringOrNoneWithNegative = serde_json::from_str(json).expect("it parses");
        assert_eq!(result.value, expected);
    }

    #[rstest]
    #[case(r#"{"value": true}"#)]
    #[case(r#"{"value": "seven"}"#)]
    #[case(r#"{"value": 1.5}"#)]
    #[case(r#"{"value": [7]}"#)]
    #[case(r#"{"value": {"count": 7}}"#)]
    fn test_deserialize_u64_or_string_or_none_with_negative_as_none_errors(#[case] json: &str) {
        assert!(serde_json::from_str::<U64OrStringOrNoneWithNegative>(json).is_err());
    }

    #[derive(Debug, Deserialize)]
    struct F64OrStringOrNone {
        #[serde(default, deserialize_with = "deserialize_f64_or_string_or_none")]
        value: Option<f64>,
    }

    #[rstest]
    #[case(r#"{"value": 4443.716}"#, Some(4443.716))]
    #[case(r#"{"value": 12}"#, Some(12.0))]
    #[case(r#"{"value": "3383.948"}"#, Some(3383.948))]
    #[case(r#"{"value": false}"#, None)]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_f64_or_string_or_none(#[case] json: &str, #[case] expected: Option<f64>) {
        let result: F64OrStringOrNone = serde_json::from_str(json).expect("it parses");
        assert_eq!(result.value, expected);
    }

    #[rstest]
    #[case(r#"{"value": true}"#)]
    #[case(r#"{"value": "high"}"#)]
    #[case(r#"{"value": "NaN"}"#)]
    #[case(r#"{"value": "inf"}"#)]
    #[case(r#"{"value": [1.5]}"#)]
    fn test_deserialize_f64_or_string_or_none_errors(#[case] json: &str) {
        assert!(serde_json::from_str::<F64OrStringOrNone>(json).is_err());
    }

    #[rstest]
    #[case(r#"{"u64": 1}"#, Some(1))]
    #[case(r#"{"u64": false}"#, None)]
    #[case(r#"{"u64": null}"#, None)]
    #[case(r#"{"u64": -1}"#, None)]
    fn test_deserialize_u64_or_none_with_negative_as_none(
        #[case] test_case: &str,
        #[case] expected_result: Option<u64>,
    ) {
        let u64_or_none: U64OrNoneWithNegativeAsNone =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, u64_or_none.u64);
    }

    #[rstest]
    #[case(
        r#"{"u64": "1"}"#,
        r#"expected u64, false, null, or negative number, got `"1"` at line 1 column 12"#
    )]
    #[case(
        r#"{"u64": true}"#,
        r#"expected u64, false, null, or negative number, got `true` at line 1 column 13"#
    )]
    fn test_deserialize_u64_or_none_with_negative_as_none_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let u64_or_none: Result<U64OrNoneWithNegativeAsNone, serde_json::Error> =
            serde_json::from_str(test_case);
        assert!(u64_or_none.is_err(), "The serializer should emit an error");
        assert_eq!(
            u64_or_none.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct BoolOrInt {
        #[serde(deserialize_with = "deserialize_bool_or_int")]
        pub value: bool,
    }

    #[rstest]
    #[case(r#"{"value": true}"#, true)]
    #[case(r#"{"value": false}"#, false)]
    #[case(r#"{"value": 1}"#, true)]
    #[case(r#"{"value": 0}"#, false)]
    fn test_deserialize_bool_or_int(#[case] test_case: &str, #[case] expected_result: bool) {
        let bool_or_int: BoolOrInt =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, bool_or_int.value);
    }

    #[rstest]
    #[case(
        r#"{"value": 2}"#,
        r#"invalid value: integer `2`, expected bool or integer (0/1) at line 1 column 11"#
    )]
    #[case(
        r#"{"value": -1}"#,
        r#"invalid value: integer `-1`, expected bool or integer (0/1) at line 1 column 12"#
    )]
    #[case(
        r#"{"value": "true"}"#,
        r#"invalid type: string "true", expected bool or integer (0/1) at line 1 column 16"#
    )]
    fn test_deserialize_bool_or_int_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let bool_or_int: Result<BoolOrInt, serde_json::Error> = serde_json::from_str(test_case);
        assert!(
            bool_or_int.is_err(),
            "The deserializer should emit an error"
        );
        assert_eq!(
            bool_or_int.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct OptionalBoolOrInt {
        #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
        pub value: Option<bool>,
    }

    #[rstest]
    #[case(r#"{"value": true}"#, Some(true))]
    #[case(r#"{"value": false}"#, Some(false))]
    #[case(r#"{"value": 1}"#, Some(true))]
    #[case(r#"{"value": 0}"#, Some(false))]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_optional_bool_or_int(
        #[case] test_case: &str,
        #[case] expected_result: Option<bool>,
    ) {
        let optional: OptionalBoolOrInt =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, optional.value);
    }

    /// A populated value goes through `deserialize_bool_or_int`, so the two
    /// helpers reject the same inputs with the same message.
    #[rstest]
    #[case(
        r#"{"value": 2}"#,
        r#"invalid value: integer `2`, expected bool or integer (0/1) at line 1 column 11"#
    )]
    #[case(
        r#"{"value": "true"}"#,
        r#"invalid type: string "true", expected bool or integer (0/1) at line 1 column 16"#
    )]
    fn test_deserialize_optional_bool_or_int_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let optional: Result<OptionalBoolOrInt, serde_json::Error> =
            serde_json::from_str(test_case);
        assert_eq!(
            optional
                .expect_err("The deserializer should emit an error")
                .to_string(),
            expected_error_message
        );
    }

    #[derive(Debug, Deserialize)]
    pub struct U64OrString {
        #[serde(deserialize_with = "deserialize_u64_or_string")]
        pub value: u64,
    }

    #[rstest]
    #[case(r#"{"value": "1"}"#, 1)]
    #[case(r#"{"value": 1}"#, 1)]
    #[case(r#"{"value": "0"}"#, 0)]
    #[case(r#"{"value": 0}"#, 0)]
    #[case(r#"{"value": "18446744073709551615"}"#, u64::MAX)]
    fn test_deserialize_u64_or_string(#[case] test_case: &str, #[case] expected_result: u64) {
        let u64_or_string: U64OrString =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, u64_or_string.value);
    }

    #[rstest]
    #[case(
        r#"{"value": "abc"}"#,
        r#"invalid value: string "abc", expected u64 or a string at line 1 column 15"#
    )]
    #[case(
        r#"{"value": "-1"}"#,
        r#"invalid value: string "-1", expected u64 or a string at line 1 column 14"#
    )]
    fn test_deserialize_u64_or_string_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let u64_or_string: Result<U64OrString, serde_json::Error> = serde_json::from_str(test_case);
        assert!(
            u64_or_string.is_err(),
            "The deserializer should emit an error"
        );
        assert_eq!(
            u64_or_string.err().unwrap().to_string(),
            expected_error_message
        );
    }

    #[rstest]
    #[case(
        r#"{"bar": "abc"}"#,
        r#"invalid value: string "abc", expected i64 or a string at line 1 column 13"#
    )]
    #[case(
        r#"{"bar": true}"#,
        r#"invalid type: boolean `true`, expected i64 or a string at line 1 column 12"#
    )]
    fn test_deserialize_i64_or_string_errors(
        #[case] test_case: &str,
        #[case] expected_error_message: &str,
    ) {
        let foo: Result<Foo, serde_json::Error> = serde_json::from_str(test_case);
        assert!(foo.is_err(), "The deserializer should emit an error");
        assert_eq!(foo.err().unwrap().to_string(), expected_error_message);
    }
}
