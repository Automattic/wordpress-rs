use serde::{
    Deserialize, Serialize, Serializer,
    de::{self, DeserializeOwned},
    ser,
};
use std::{fmt, marker::PhantomData};

pub fn treat_error_as_none<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// Deserialize an optional value the API may send as boolean `false` when it is
/// absent, which PHP endpoints do in place of `null`.
///
/// Accepts:
/// - Boolean `false` → `None`
/// - `null` → `None`
/// - Anything else → deserialized as `T`
///
/// This is the type-generic counterpart of [`crate::deserialize_false_or_string`]
/// and the `false`-tolerant helpers in [`crate::numeric`].
///
/// # Errors
///
/// Returns an error for boolean `true`, and for any other value that is not a
/// valid `T`.
pub fn deserialize_false_as_none<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(false) | serde_json::Value::Null => Ok(None),
        serde_json::Value::Bool(true) => Err(de::Error::invalid_value(
            de::Unexpected::Bool(true),
            &"boolean `false`, `null`, or a value",
        )),
        value => serde_json::from_value(value)
            .map(Some)
            .map_err(de::Error::custom),
    }
}

/// Serialize a value as a JSON string embedded within the parent JSON structure.
///
/// This function serializes the value to a JSON string, then embeds that string
/// as a string field in the parent object. Useful for APIs that expect nested
/// JSON to be passed as an escaped string rather than as a nested object.
///
/// # Errors
///
/// Returns an error if the value cannot be serialized to JSON.
pub fn serialize_as_json_string<T, S, E>(value: &T, s: S) -> Result<S::Ok, E>
where
    T: Serialize,
    S: Serializer<Error = E>,
    E: serde::ser::Error,
{
    serde_json::to_string(value)
        .map_err(|e| ser::Error::custom(e.to_string()))?
        .serialize(s)
}

/// Deserialize a JSON array that is encoded as a string.
///
/// Some APIs return arrays as escaped JSON strings rather than native JSON arrays.
/// This function parses the string and deserializes it as a `Vec<T>`.
///
/// Accepts:
/// - Non-empty string containing a JSON array → `Some(Vec<T>)`
/// - Empty string `""` → `None`
///
/// # Errors
///
/// Returns an error if the string contains invalid JSON or is not an array.
pub fn deserialize_from_string_of_json_array<'de, T, D>(
    deserializer: D,
) -> Result<Option<Vec<T>>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    deserializer.deserialize_any(StringOfJsonArrayVisitor::<T>(PhantomData))
}

// Use `PhantomData` to avoid "unused generic `T` error"
struct StringOfJsonArrayVisitor<T>(PhantomData<T>);

impl<T: DeserializeOwned> de::Visitor<'_> for StringOfJsonArrayVisitor<T> {
    type Value = Option<Vec<T>>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a string containing json array")
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if v.is_empty() {
            Ok(None)
        } else {
            serde_json::from_str(v).map_err(E::custom)
        }
    }
}

/// Deserialize an optional object the API may send as `null`, boolean `false`,
/// or an empty array when there isn't one. PHP encodes an empty object as `[]`.
///
/// Accepts:
/// - An object → deserialized as `T`
/// - `null`, `false`, or `[]` → `None`
///
/// # Errors
///
/// Returns an error for an object that is not a valid `T`, and for any other
/// value.
pub fn deserialize_object_or_none<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    object_or_none(serde_json::Value::deserialize(deserializer)?).map_err(de::Error::custom)
}

/// Deserialize an optional object the API may send as an empty object or
/// array, an empty string, `false`, or `null` when there isn't one.
///
/// Accepts:
/// - An object with members → deserialized as `T`
/// - `{}`, `[]`, `""`, `false`, or `null` → `None`
///
/// # Errors
///
/// Returns an error for an object that is not a valid `T`, and for any other
/// value.
pub fn deserialize_object_or_empty_as_none<'de, T, D>(
    deserializer: D,
) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Object(object) if object.is_empty() => Ok(None),
        serde_json::Value::String(text) if text.is_empty() => Ok(None),
        value => object_or_none(value).map_err(de::Error::custom),
    }
}

/// Deserialize an optional object that WordPress.com may replace with the error
/// it couldn't fetch it with: an object with an `errors` member, as PHP encodes
/// a `WP_Error`.
///
/// Accepts what [`deserialize_object_or_none`] accepts, and reads an object with
/// an `errors` member as `None`.
///
/// # Errors
///
/// Returns an error for any other object that is not a valid `T`, and for any
/// other value.
pub fn deserialize_object_or_wp_error_as_none<'de, T, D>(
    deserializer: D,
) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: de::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Object(object) if object.contains_key("errors") => Ok(None),
        value => object_or_none(value).map_err(de::Error::custom),
    }
}

/// Deserialize a boolean that WordPress.com may replace with an error: an object
/// with an `errors` member, as PHP encodes a `WP_Error`.
///
/// Accepts:
/// - `true` or `false` → `Some(bool)`
/// - An object with an `errors` member → `None`
///
/// # Errors
///
/// Returns an error for any other value, including `null`.
pub fn deserialize_bool_or_wp_error_as_none<'de, D>(
    deserializer: D,
) -> Result<Option<bool>, D::Error>
where
    D: de::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(value) => Ok(Some(value)),
        serde_json::Value::Object(object) if object.contains_key("errors") => Ok(None),
        other => Err(de::Error::custom(format!(
            "expected a boolean or an error, got {other}"
        ))),
    }
}

fn object_or_none<T: DeserializeOwned>(value: serde_json::Value) -> Result<Option<T>, String> {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(false) => Ok(None),
        serde_json::Value::Array(array) if array.is_empty() => Ok(None),
        value @ serde_json::Value::Object(_) => serde_json::from_value(value)
            .map(Some)
            .map_err(|error| error.to_string()),
        other => Err(format!(
            "expected an object, `null`, `false`, or `[]`, got {other}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Deserialize)]
    struct Identified {
        id: u64,
    }

    #[derive(Debug, Deserialize)]
    struct ObjectOrNone {
        #[serde(default, deserialize_with = "deserialize_object_or_none")]
        value: Option<Identified>,
    }

    #[derive(Debug, Deserialize)]
    struct ObjectOrEmpty {
        #[serde(default, deserialize_with = "deserialize_object_or_empty_as_none")]
        value: Option<Identified>,
    }

    #[derive(Debug, Deserialize)]
    struct ObjectOrWpError {
        #[serde(default, deserialize_with = "deserialize_object_or_wp_error_as_none")]
        value: Option<Identified>,
    }

    #[derive(Debug, Deserialize)]
    struct BoolOrWpError {
        #[serde(deserialize_with = "deserialize_bool_or_wp_error_as_none")]
        value: Option<bool>,
    }

    const WP_ERROR: &str =
        r#"{"errors": {"site_gone": ["Gone"]}, "error_data": {"site_gone": 410}}"#;

    #[rstest]
    #[case(r#"{"value": {"id": 1}}"#, Some(Identified { id: 1 }))]
    #[case(r#"{"value": {}}"#, None)]
    #[case(r#"{"value": []}"#, None)]
    #[case(r#"{"value": ""}"#, None)]
    #[case(r#"{"value": false}"#, None)]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_object_or_empty_as_none(
        #[case] json: &str,
        #[case] expected: Option<Identified>,
    ) {
        let result: ObjectOrEmpty = serde_json::from_str(json).expect("it parses");
        assert_eq!(result.value, expected);
    }

    #[rstest]
    #[case(r#"{"value": {"id": "not a number"}}"#)]
    #[case(r#"{"value": true}"#)]
    #[case(r#"{"value": "text"}"#)]
    #[case(r#"{"value": [{"id": 1}]}"#)]
    fn test_deserialize_object_or_empty_as_none_errors(#[case] json: &str) {
        assert!(serde_json::from_str::<ObjectOrEmpty>(json).is_err());
    }

    #[rstest]
    #[case(r#"{"value": {"id": 1}}"#, Some(Identified { id: 1 }))]
    #[case(r#"{"value": null}"#, None)]
    #[case(r#"{"value": false}"#, None)]
    #[case(r#"{"value": []}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_deserialize_object_or_none(#[case] json: &str, #[case] expected: Option<Identified>) {
        let result: ObjectOrNone = serde_json::from_str(json).expect("it parses");
        assert_eq!(result.value, expected);
    }

    #[rstest]
    #[case(r#"{"value": {"id": "not a number"}}"#)]
    #[case(r#"{"value": true}"#)]
    #[case(r#"{"value": "text"}"#)]
    #[case(r#"{"value": [1]}"#)]
    fn test_deserialize_object_or_none_errors(#[case] json: &str) {
        assert!(serde_json::from_str::<ObjectOrNone>(json).is_err());
    }

    #[test]
    fn test_deserialize_object_or_wp_error_as_none() {
        let error = format!(r#"{{"value": {WP_ERROR}}}"#);
        let result: ObjectOrWpError = serde_json::from_str(&error).expect("it parses");
        assert_eq!(result.value, None);
        let result: ObjectOrWpError =
            serde_json::from_str(r#"{"value": {"id": 1}}"#).expect("it parses");
        assert_eq!(result.value, Some(Identified { id: 1 }));
        assert!(serde_json::from_str::<ObjectOrWpError>(r#"{"value": {"id": "x"}}"#).is_err());
    }

    #[test]
    fn test_deserialize_bool_or_wp_error_as_none() {
        let read = |json: &str| serde_json::from_str::<BoolOrWpError>(json).map(|r| r.value);
        assert_eq!(read(r#"{"value": true}"#).expect("it parses"), Some(true));
        assert_eq!(read(r#"{"value": false}"#).expect("it parses"), Some(false));
        assert_eq!(
            read(&format!(r#"{{"value": {WP_ERROR}}}"#)).expect("it parses"),
            None
        );
        assert!(read(r#"{"value": null}"#).is_err());
        assert!(read(r#"{"value": 1}"#).is_err());
    }

    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    pub struct Inner {
        pub name: String,
        pub value: i32,
    }

    #[derive(Debug, Serialize)]
    pub struct SerializeAsJsonString {
        #[serde(serialize_with = "serialize_as_json_string")]
        pub data: Inner,
    }

    #[test]
    fn test_serialize_as_json_string() {
        let obj = SerializeAsJsonString {
            data: Inner {
                name: "test".to_string(),
                value: 42,
            },
        };
        let json = serde_json::to_string(&obj).expect("Should serialize");
        assert_eq!(json, r#"{"data":"{\"name\":\"test\",\"value\":42}"}"#);
    }

    #[test]
    fn test_serialize_as_json_string_with_vec() {
        #[derive(Debug, Serialize)]
        pub struct SerializeVecAsJsonString {
            #[serde(serialize_with = "serialize_as_json_string")]
            pub items: Vec<i32>,
        }

        let obj = SerializeVecAsJsonString {
            items: vec![1, 2, 3],
        };
        let json = serde_json::to_string(&obj).expect("Should serialize");
        assert_eq!(json, r#"{"items":"[1,2,3]"}"#);
    }

    #[derive(Debug, Deserialize)]
    pub struct StringOfJsonArray {
        #[serde(deserialize_with = "deserialize_from_string_of_json_array")]
        pub items: Option<Vec<i32>>,
    }

    #[rstest]
    #[case(r#"{"items": "[1, 2, 3]"}"#, Some(vec![1, 2, 3]))]
    #[case(r#"{"items": "[]"}"#, Some(vec![]))]
    #[case(r#"{"items": ""}"#, None)]
    fn test_deserialize_from_string_of_json_array(
        #[case] test_case: &str,
        #[case] expected_result: Option<Vec<i32>>,
    ) {
        let string_of_json_array: StringOfJsonArray =
            serde_json::from_str(test_case).expect("Test case should be a valid JSON");
        assert_eq!(expected_result, string_of_json_array.items);
    }

    #[derive(Debug, Deserialize)]
    pub struct StringOfJsonArrayObjects {
        #[serde(deserialize_with = "deserialize_from_string_of_json_array")]
        pub items: Option<Vec<Inner>>,
    }

    #[test]
    fn test_deserialize_from_string_of_json_array_with_objects() {
        let json = r#"{"items": "[{\"name\":\"a\",\"value\":1},{\"name\":\"b\",\"value\":2}]"}"#;
        let result: StringOfJsonArrayObjects =
            serde_json::from_str(json).expect("Test case should be a valid JSON");
        assert_eq!(
            result.items,
            Some(vec![
                Inner {
                    name: "a".to_string(),
                    value: 1
                },
                Inner {
                    name: "b".to_string(),
                    value: 2
                }
            ])
        );
    }

    #[rstest]
    #[case(r#"{"items": "invalid json"}"#)]
    #[case(r#"{"items": "[1, 2, invalid]"}"#)]
    fn test_deserialize_from_string_of_json_array_errors(#[case] test_case: &str) {
        let result: Result<StringOfJsonArray, serde_json::Error> = serde_json::from_str(test_case);
        assert!(result.is_err(), "The deserializer should emit an error");
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct TreatErrorAsNone {
        #[serde(default, deserialize_with = "treat_error_as_none")]
        inner: Option<Inner>,
    }

    #[test]
    fn test_treat_error_as_none_success() {
        let json = r#"{"inner": {"name": "test", "value": 42}}"#;
        let result: TreatErrorAsNone = serde_json::from_str(json).unwrap();
        assert_eq!(
            result.inner,
            Some(Inner {
                name: "test".to_string(),
                value: 42
            })
        );
    }

    #[test]
    fn test_treat_error_as_none_missing_field() {
        let json = r#"{"inner": {"name": "test"}}"#;
        let result: TreatErrorAsNone = serde_json::from_str(json).unwrap();
        assert_eq!(result.inner, None);
    }

    #[test]
    fn test_treat_error_as_none_wrong_type() {
        let json = r#"{"inner": {"name": 123, "value": 42}}"#;
        let result: TreatErrorAsNone = serde_json::from_str(json).unwrap();
        assert_eq!(result.inner, None);
    }

    #[test]
    fn test_treat_error_as_none_empty_object() {
        let json = r#"{"inner": {}}"#;
        let result: TreatErrorAsNone = serde_json::from_str(json).unwrap();
        assert_eq!(result.inner, None);
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct FalseAsNoneValue {
        id: u64,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct FalseAsNone {
        #[serde(deserialize_with = "deserialize_false_as_none")]
        inner: Option<FalseAsNoneValue>,
    }

    #[rstest]
    #[case(r#"{"inner": false}"#, None)]
    #[case(r#"{"inner": null}"#, None)]
    #[case(r#"{"inner": {"id": 7}}"#, Some(FalseAsNoneValue { id: 7 }))]
    fn test_deserialize_false_as_none(
        #[case] json: &str,
        #[case] expected: Option<FalseAsNoneValue>,
    ) {
        let result: FalseAsNone = serde_json::from_str(json).unwrap();
        assert_eq!(result.inner, expected);
    }

    #[rstest]
    #[case::boolean_true(r#"{"inner": true}"#)]
    #[case::malformed_value(r#"{"inner": {"id": "x"}}"#)]
    fn test_deserialize_false_as_none_errors(#[case] json: &str) {
        let result = serde_json::from_str::<FalseAsNone>(json);
        assert!(result.is_err(), "The deserializer should emit an error");
    }
}
