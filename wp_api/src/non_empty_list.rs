//! Lists that always have at least one item, for parameters an empty list would break.
//!
//! A list type that only Rust checks isn't enough: Swift and Kotlin build a record from its
//! fields, so they could still pass an empty list. A list made by [`crate::non_empty_list!`] has a
//! required `first` item and the `rest` after it, so no language can build an empty one.

/// The error for a list that had to have at least one item but was empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the list is empty")]
pub struct EmptyListError;

/// Declares a list of `$item` that always has at least one item: a record with a required
/// `first` item and the `rest` after it.
///
/// It also implements `TryFrom<Vec<$item>>`, which fails with [`EmptyListError`] on an empty
/// list, and an `iter` over every item, `first` included.
///
/// Add `Serialize` after the item type when a request body sends the list as a JSON array. The
/// list then serializes as an array of its items, `first` included. `$item` must implement
/// `Serialize` too.
///
/// # Example
/// ```rust,ignore
/// wp_api::non_empty_list!(
///     /// The notes to mark.
///     NotificationReadChanges, NotificationReadChange
/// );
///
/// wp_api::non_empty_list!(
///     /// The keys to save, sent as an array.
///     ReaderSavedBulkKeys, ReaderSavedBulkKey, Serialize
/// );
/// ```
#[macro_export]
macro_rules! non_empty_list {
    ($(#[$meta:meta])* $name:ident, $item:ty, Serialize) => {
        $crate::non_empty_list!($(#[$meta])* $name, $item);

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                serializer.collect_seq(self.iter())
            }
        }
    };
    ($(#[$meta:meta])* $name:ident, $item:ty) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, ::uniffi::Record)]
        pub struct $name {
            pub first: $item,
            /// The items after `first`.
            #[uniffi(default = [])]
            pub rest: ::std::vec::Vec<$item>,
        }

        impl $name {
            /// Every item, `first` included, in order.
            pub fn iter(&self) -> impl ::core::iter::Iterator<Item = &$item> {
                ::core::iter::once(&self.first).chain(self.rest.iter())
            }
        }

        impl ::core::convert::TryFrom<::std::vec::Vec<$item>> for $name {
            type Error = $crate::non_empty_list::EmptyListError;

            fn try_from(
                items: ::std::vec::Vec<$item>,
            ) -> ::core::result::Result<Self, Self::Error> {
                let mut items = items.into_iter();
                let first = items.next().ok_or($crate::non_empty_list::EmptyListError)?;
                Ok(Self {
                    first,
                    rest: items.collect(),
                })
            }
        }
    };
}
