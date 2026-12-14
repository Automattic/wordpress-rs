use fluent_syntax::{
    ast::{Entry, Expression, InlineExpression, PatternElement},
    parser::Slice,
};

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryPlaceable(pub String);

impl EntryPlaceable {
    /// Returns the variable an inline expression names, when it's a variable reference such as
    /// `$count`. Other expressions return `None`.
    fn from_inline<'s, S>(inline: &InlineExpression<S>) -> Option<Self>
    where
        S: Slice<'s>,
    {
        if let InlineExpression::VariableReference { id } = inline {
            Some(Self(id.name.as_ref().to_string()))
        } else {
            // Only `fluent_syntax::ast::InlineExpression::VariableReference` supported
            None
        }
    }
}

/// A placeable or selector in a pattern is a function call, such as `NUMBER($count)`, whose
/// variables the generated function wouldn't take.
struct CallsAFunction;

/// Collects the variables a pattern reads, and the text that documents it.
///
/// A variable goes into `placeables` when the pattern reads it in a placeable of its own, such
/// as `{ $name }`, or as a select expression's selector, such as `{ $count -> … }`. Each
/// variable goes in once, in the order the pattern first reads it.
///
/// A placeable or a selector that's a function call, such as `{ NUMBER($count) }` or
/// `{ NUMBER($count) -> … }`, is an error: the variables inside it wouldn't be collected, so the
/// generated function wouldn't take them.
///
/// `documentation` gets the pattern's text, with each collected variable written as `{$name}`.
/// A select expression adds only its default variant's text, but the variables of all its
/// variants go into `placeables`.
fn read_pattern<'s, S>(
    elements: &[PatternElement<S>],
    placeables: &mut Vec<EntryPlaceable>,
    documentation: &mut String,
) -> Result<(), CallsAFunction>
where
    S: Slice<'s>,
{
    for element in elements {
        match element {
            PatternElement::TextElement { value } => documentation.push_str(value.as_ref()),
            PatternElement::Placeable {
                expression: Expression::Inline(inline),
            } => {
                if let InlineExpression::FunctionReference { .. } = inline {
                    return Err(CallsAFunction);
                }
                if let Some(placeable) = EntryPlaceable::from_inline(inline) {
                    documentation.push_str(format!("{{${}}}", placeable.0).as_str());
                    push_once(placeable, placeables);
                }
            }
            PatternElement::Placeable {
                expression: Expression::Select { selector, variants },
            } => {
                if let InlineExpression::FunctionReference { .. } = selector {
                    return Err(CallsAFunction);
                }
                if let Some(placeable) = EntryPlaceable::from_inline(selector) {
                    push_once(placeable, placeables);
                }
                for variant in variants {
                    let mut variant_documentation = String::new();
                    read_pattern(
                        &variant.value.elements,
                        placeables,
                        &mut variant_documentation,
                    )?;
                    if variant.default {
                        documentation.push_str(&variant_documentation);
                    }
                }
            }
        }
    }
    Ok(())
}

fn push_once(placeable: EntryPlaceable, placeables: &mut Vec<EntryPlaceable>) {
    if !placeables.contains(&placeable) {
        placeables.push(placeable);
    }
}

#[derive(Debug)]
pub struct TranslationEntry {
    pub documentation: String,
    pub key: String,
    pub placeables: Vec<EntryPlaceable>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LocalizationFileContentsParsingError {
    #[error("Localization file contents couldn't be parsed")]
    Generic,
    #[error(
        "Message `{key}` calls a function, such as `NUMBER($count)`. Its generated function wouldn't take the variables inside the call. Use the variable itself, such as `{{ $count -> … }}`."
    )]
    CallsAFunction { key: String },
}

pub fn parse<'s, S>(
    input: S,
) -> Result<impl Iterator<Item = TranslationEntry>, LocalizationFileContentsParsingError>
where
    S: Slice<'s>,
{
    let resource = fluent_syntax::parser::parse(input)
        .map_err(|_| LocalizationFileContentsParsingError::Generic)?;
    let entries = resource
        .body
        .into_iter()
        .filter_map(|e| match e {
            Entry::Message(message) => Some(message),
            _ => None,
        })
        .map(|message| {
            let key = message.id.name.as_ref().to_string();
            let mut documentation = String::new();
            let mut placeables = Vec::new();
            if let Some(pattern) = message.value {
                read_pattern(&pattern.elements, &mut placeables, &mut documentation).map_err(
                    |CallsAFunction| LocalizationFileContentsParsingError::CallsAFunction {
                        key: key.clone(),
                    },
                )?;
            }
            Ok(TranslationEntry {
                documentation,
                key,
                placeables,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(entries.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str) -> TranslationEntry {
        parse(source)
            .expect("the source parses")
            .next()
            .expect("the source has a message")
    }

    #[test]
    fn reads_variables() {
        let entry = entry("greeting = Hello, {$name}, from {$place}.\n");
        assert_eq!(entry.key, "greeting");
        assert_eq!(
            entry.placeables,
            [
                EntryPlaceable("name".to_string()),
                EntryPlaceable("place".to_string())
            ]
        );
        assert_eq!(entry.documentation, "Hello, {$name}, from {$place}.");
    }

    #[test]
    fn reads_a_plural_selector_and_its_variants_variables_once() {
        let entry = entry(
            "likes = { $count ->\n    [one] { $count } like by {$name}\n   *[other] { $count } likes by {$name}\n}\n",
        );
        assert_eq!(
            entry.placeables,
            [
                EntryPlaceable("count".to_string()),
                EntryPlaceable("name".to_string())
            ]
        );
        assert_eq!(entry.documentation, "{$count} likes by {$name}");
    }

    #[test]
    fn reads_a_plural_selector_that_no_variant_shows() {
        let entry = entry("likes = { $count ->\n    [one] One like\n   *[other] Many likes\n}\n");
        assert_eq!(entry.placeables, [EntryPlaceable("count".to_string())]);
        assert_eq!(entry.documentation, "Many likes");
    }

    #[test]
    fn documents_the_text_around_a_plural() {
        let entry = entry(
            "likes = {$name} has { $count ->\n    [one] one like\n   *[other] {$count} likes\n} today.\n",
        );
        assert_eq!(
            entry.placeables,
            [
                EntryPlaceable("name".to_string()),
                EntryPlaceable("count".to_string())
            ]
        );
        assert_eq!(entry.documentation, "{$name} has {$count} likes today.");
    }

    #[test]
    fn reads_a_select_inside_a_variant() {
        let entry = entry(
            "shared = { $count ->\n    [one] { $gender ->\n        [female] She shared one\n       *[other] They shared one\n    }\n   *[other] { $gender ->\n        [female] She shared {$count}\n       *[other] They shared {$count}\n    }\n}\n",
        );
        assert_eq!(
            entry.placeables,
            [
                EntryPlaceable("count".to_string()),
                EntryPlaceable("gender".to_string())
            ]
        );
        assert_eq!(entry.documentation, "They shared {$count}");
    }

    /// A function call would hide its variables from the generated function, so it fails the
    /// file, whether it selects a variant or shows a value, and in a variant too.
    #[test]
    fn a_function_call_is_an_error() {
        for source in [
            "place = { NUMBER($position, type: \"ordinal\") ->\n    [one] {$position}st\n   *[other] {$position}th\n}\n",
            "likes = { NUMBER($count) } likes\n",
            "likes = { $count ->\n    [one] One like\n   *[other] { NUMBER($count) } likes\n}\n",
        ] {
            let key = source.split(' ').next().expect("a key").to_string();
            assert_eq!(
                parse(source).err(),
                Some(LocalizationFileContentsParsingError::CallsAFunction { key }),
                "{source}"
            );
        }
        let error = LocalizationFileContentsParsingError::CallsAFunction {
            key: "likes".to_string(),
        };
        assert!(
            error.to_string().ends_with("such as `{ $count -> … }`."),
            "{error}"
        );
    }
}
