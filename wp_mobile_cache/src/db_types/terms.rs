use crate::{RowId, db_types::row_ext::ColumnIndex};
use wp_api::{taxonomies::TaxonomyType, terms::TermId};

/// Column indexes for the terms_view_context table.
/// These must match the order of columns in the CREATE TABLE statement.
#[repr(usize)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum TermViewContextColumn {
    Rowid = 0,
    DbSiteId = 1,
    Id = 2,
    Taxonomy = 3,
    Name = 4,
    Slug = 5,
    Parent = 6,
    Description = 7,
    Link = 8,
}

impl ColumnIndex for TermViewContextColumn {
    fn as_index(&self) -> usize {
        *self as usize
    }
}

/// A category, tag or other term stored for a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbTerm {
    pub row_id: RowId,
    pub db_site_id: RowId,
    pub id: TermId,
    pub taxonomy: TaxonomyType,
    /// The name as the REST API returns it, which is HTML-encoded (`Tom &amp; Jerry`).
    pub name: String,
    pub slug: String,
    /// The parent category as the REST API returns it: `TermId(0)` for a top-level category,
    /// and `None` for a tag.
    pub parent: Option<TermId>,
    pub description: String,
    pub link: String,
}
