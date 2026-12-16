use crate::{RowId, db_types::row_ext::ColumnIndex};
use wp_api::media::MediaWithViewContext;

/// Column indexes for media_view_context table.
/// These must match the order of columns in the CREATE TABLE statement.
#[repr(usize)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum MediaViewContextColumn {
    Rowid = 0,
    DbSiteId = 1,
    Id = 2,
    Date = 3,
    DateGmt = 4,
    Link = 5,
    Modified = 6,
    ModifiedGmt = 7,
    Slug = 8,
    Status = 9,
    PostType = 10,
    Author = 11,
    CommentStatus = 12,
    PingStatus = 13,
    Template = 14,
    AltText = 15,
    MediaType = 16,
    MimeType = 17,
    SourceUrl = 18,
    PostId = 19,
    GuidRendered = 20,
    TitleRendered = 21,
    CaptionRendered = 22,
    DescriptionRendered = 23,
    MediaDetails = 24,
    LastFetchedAt = 25,
    AdditionalFields = 26,
}

impl ColumnIndex for MediaViewContextColumn {
    fn as_index(&self) -> usize {
        *self as usize
    }
}

pub struct DbMediaWithViewContext {
    pub row_id: RowId,
    pub db_site_id: RowId,
    pub media: MediaWithViewContext,
    pub last_fetched_at: String,
}
